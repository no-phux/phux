use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use phux_config::BrowserCertificate;
use phux_dial::cert;
use rustls::client::ResolvesClientCert;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::sign::CertifiedKey;
use rustls::{ClientConfig, ServerConfig, SignatureScheme};
use tokio_rustls::{LazyConfigAcceptor, TlsConnector};

use super::{Browsers, HTTP, Shown, pair_in};
use crate::transport::tls::{ClientAuth, server_config};

type Tested<T = ()> = Result<T, Box<dyn std::error::Error>>;

const NAME: &str = "box.tail12.ts.net";

fn renew(source: &BrowserCertificate, shown: &Shown) -> Result<bool, String> {
    super::renew(source, shown, &|| false)
}

/// Whether the server asked for a certificate of the client.
#[derive(Debug, Default)]
struct Asked(AtomicBool);

impl ResolvesClientCert for Asked {
    fn resolve(&self, _: &[&[u8]], _: &[SignatureScheme]) -> Option<Arc<CertifiedKey>> {
        self.0.store(true, Ordering::Relaxed);
        None
    }

    fn has_certs(&self) -> bool {
        false
    }
}

/// A pair for these names, in two files that begin with `called`.
fn pair(dir: &Path, called: &str, names: &[&str]) -> Tested<BrowserCertificate> {
    let [cert, key] = ["pem", "key"].map(|end| dir.join(format!("{called}.{end}")));
    let names: Vec<_> = names.iter().map(|&name| name.to_owned()).collect();
    cert::ensure_self_signed_for(&cert, &key, &names)?;
    Ok(BrowserCertificate::Files { cert, key })
}

/// The server's own config, which asks for a certificate as in paired mode.
fn own(dir: &Path) -> Tested<(Arc<ServerConfig>, CertificateDer<'static>)> {
    let BrowserCertificate::Files { cert, key } = pair(dir, "own", &[NAME])? else {
        return Err("no files".into());
    };
    let paths = crate::workload::WorkloadPaths::in_dir(dir);
    crate::workload::init_authority(&paths.ca_cert, &paths.ca_key)?;
    let roots = crate::workload::authority_certificate(&paths.ca_cert)?.into();
    let config = server_config(&cert, &key, ClientAuth::Requested(&roots), &[])?;
    Ok((Arc::new(config), cert::load_certs(&cert)?.remove(0)))
}

/// The leaf that a client gets which says this, and whether it was asked for one.
async fn meets(
    shown: &Shown,
    own: &Arc<ServerConfig>,
    name: &str,
    alpn: &[&[u8]],
) -> Tested<(CertificateDer<'static>, bool)> {
    let asked = Arc::new(Asked::default());
    let trust = phux_dial::tls::client_config(&phux_dial::CertTrust::SkipVerify, None)?;
    let mut client: ClientConfig = trust;
    client.client_auth_cert_resolver = Arc::<Asked>::clone(&asked);
    client.alpn_protocols = alpn.iter().map(|one| one.to_vec()).collect();
    let (ours, theirs) = tokio::io::duplex(64 * 1024);
    let served = async {
        let acceptor = rustls::server::Acceptor::default();
        let start = LazyConfigAcceptor::new(acceptor, theirs).await?;
        let config = shown.to(&start.client_hello());
        start
            .into_stream(config.unwrap_or_else(|| own.clone()))
            .await
    };
    let name = ServerName::try_from(name.to_owned())?;
    let connector = TlsConnector::from(Arc::new(client));
    let (served, met) = tokio::join!(served, connector.connect(name, ours));
    served?;
    let leaf = met?
        .get_ref()
        .1
        .peer_certificates()
        .and_then(<[_]>::first)
        .cloned();
    Ok((
        leaf.ok_or("no certificate")?,
        asked.0.load(Ordering::Relaxed),
    ))
}

#[tokio::test]
async fn only_a_browser_that_asks_for_its_name_gets_it() -> Tested {
    let dir = tempfile::tempdir()?;
    let (own, own_leaf) = own(dir.path())?;
    let shown = Shown::default();
    let before = meets(&shown, &own, NAME, &[HTTP]).await?;
    assert_eq!(before, (own_leaf.clone(), true), "there is none yet");

    let first = pair(dir.path(), "first", &[NAME])?;
    assert_eq!(renew(&first, &shown), Ok(true));
    assert_eq!(
        renew(&first, &shown),
        Ok(false),
        "the same again is no news"
    );
    let (leaf, asked) = meets(&shown, &own, NAME, &[b"h2", HTTP]).await?;
    assert!(leaf != own_leaf && !asked);

    // A device that pinned the server's own gets that, also by this name.
    let others: [(&str, &[&[u8]]); 5] = [
        (NAME, &[]),
        (NAME, &[b"h2"]),
        ("other.tail12.ts.net", &[HTTP]),
        ("100.64.0.7", &[HTTP]),
        ("sub.box.tail12.ts.net", &[HTTP]),
    ];
    for (name, alpn) in others {
        let met = meets(&shown, &own, name, alpn).await?;
        assert_eq!(met, (own_leaf.clone(), true), "{name} {alpn:?}");
    }

    let second = pair(dir.path(), "second", &[NAME])?;
    assert_eq!(renew(&second, &shown), Ok(true));
    let renewed = meets(&shown, &own, NAME, &[HTTP]).await?.0;
    assert!(renewed != leaf && renewed != own_leaf);
    assert_eq!(meets(&shown, &own, NAME, &[]).await?.0, own_leaf);
    Ok(())
}

#[tokio::test]
async fn one_that_is_no_good_leaves_the_last() -> Tested {
    let dir = tempfile::tempdir()?;
    let (own, _) = own(dir.path())?;
    let shown = Shown::default();
    let good = pair(dir.path(), "good", &[NAME])?;
    renew(&good, &shown)?;
    let leaf = meets(&shown, &own, NAME, &[HTTP]).await?.0;
    let other = pair(dir.path(), "other", &[NAME])?;
    let (BrowserCertificate::Files { cert, .. }, BrowserCertificate::Files { key, .. }) =
        (other, good)
    else {
        return Err("no files".into());
    };
    // As while somebody writes the two files anew.
    let gone = dir.path().join("gone.pem");
    for (cert, key) in [(cert, key.clone()), (gone, key)] {
        assert!(renew(&BrowserCertificate::Files { cert, key }, &shown).is_err());
        assert_eq!(meets(&shown, &own, NAME, &[HTTP]).await?.0, leaf);
    }
    Ok(())
}

#[test]
fn the_rest_of_a_chain_is_taken_for_the_same_certificate() -> Tested {
    let dir = tempfile::tempdir()?;
    let shown = Shown::default();
    let source = pair(dir.path(), "one", &[NAME])?;
    assert_eq!(renew(&source, &shown), Ok(true));
    let BrowserCertificate::Files { cert, .. } = &source else {
        return Err("no files".into());
    };
    let issuer = rcgen::generate_simple_self_signed(["issuer".to_owned()])?;
    let whole = std::fs::read_to_string(cert)? + &issuer.cert.pem();
    std::fs::write(cert, whole)?;
    assert_eq!(renew(&source, &shown), Ok(true));
    let chain = shown.now().ok_or("none")?.chain.clone();
    assert_eq!(chain.get(1), Some(issuer.cert.der()));
    assert_eq!(renew(&source, &shown), Ok(false));
    Ok(())
}

#[test]
fn a_pair_in_one_text_is_read_in_any_order() -> Tested {
    let made = rcgen::generate_simple_self_signed(vec![NAME.to_owned()])?;
    let (cert, key) = (made.cert.pem(), made.signing_key.serialize_pem());
    for text in [format!("{cert}{key}"), format!("{key}{cert}")] {
        assert_eq!(pair_in(text.as_bytes())?.0, [made.cert.der().clone()]);
    }
    assert!(pair_in(cert.as_bytes()).is_err());
    Ok(())
}

#[tokio::test]
async fn it_comes_by_itself_and_ends_with_the_listener() -> Tested {
    let dir = tempfile::tempdir()?;
    let browsers = Browsers::from(pair(dir.path(), "one", &[NAME])?);
    let mut shown = browsers.shown.0.subscribe();
    let soon = Duration::from_secs(10);
    tokio::time::timeout(soon, shown.wait_for(Option::is_some)).await??;
    drop(browsers);
    let ended = tokio::time::timeout(soon, shown.changed()).await?;
    assert!(ended.is_err(), "nobody renews it any more");
    Ok(())
}
