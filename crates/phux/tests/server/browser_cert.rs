//! A certificate for browsers beside the one that devices know. Only files here,
//! never `tailscale`: that would ask for a real one, with this machine's name.

use std::error::Error;
use std::fmt::Write as _;
use std::sync::Arc;

use phux_client::blocks::State;
use phux_dial::cert;
use phux_dial::tls::{CertTrust, client_config};
use phux_protocol::v2::client::Hello;
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName};

use crate::browsers::dials;
use crate::phone::{Paired, Phone};
use crate::server::until;

type Tested<T = ()> = Result<T, Box<dyn Error>>;

/// The certificate that somebody gets who asks for `localhost` and offers this.
fn shown(at: &str, alpn: &[&[u8]]) -> Tested<CertificateDer<'static>> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let mut trust = client_config(&CertTrust::SkipVerify, None)?;
        trust.alpn_protocols = alpn.iter().map(|one| one.to_vec()).collect();
        let tcp = TcpStream::connect(at).await?;
        let tls = TlsConnector::from(Arc::new(trust))
            .connect(ServerName::try_from("localhost")?, tcp)
            .await?;
        let chain = tls.get_ref().1.peer_certificates();
        let leaf = chain.and_then(<[_]>::first).cloned();
        leaf.ok_or_else(|| "no certificate".into())
    })
}

/// The paired phone comes by the name that both certificates are for.
fn phones_come(paired: &Paired) -> Tested {
    let doors = [("quic", paired.quic), ("wss", paired.web)];
    for (way, at) in doors {
        let door = format!("{way}://localhost:{}", at.port());
        let mut phone = Phone::new(paired.target(&door)?)?;
        phone.is(&door, |state| matches!(state, State::Here(_)));
    }
    Ok(())
}

#[test]
fn browsers_get_their_own_and_devices_the_one_that_they_know() -> Tested {
    const HTTP: &[&[u8]] = &[b"http/1.1"];
    let mut paired = Paired::new()?;
    let web = paired.web.to_string();
    let own = shown(&web, HTTP)?;
    phones_come(&paired)?;

    let home = paired.here.home.path();
    let [pem, key] = ["browser.pem", "browser.key"].map(|name| home.join(name));
    cert::ensure_self_signed(&pem, &key)?;
    let theirs = cert::load_certs(&pem)?.remove(0);
    let path = home.join(".config/phux/config.toml");
    let mut config = std::fs::read_to_string(&path)?;
    let (pem, key) = (pem.display(), key.display());
    write!(
        config,
        "\n[browser]\ncertificate = \"{pem}\"\nkey = \"{key}\"\n"
    )?;
    std::fs::write(&path, config)?;
    paired.here.does(&["upgrade"])?;
    until("the certificate for browsers", || {
        (shown(&web, HTTP).ok()? == theirs).then_some(())
    });
    assert_eq!(shown(&web, &[])?, own, "a device pinned this one");
    phones_come(&paired)?;

    // It opens links, and nothing to who has only the token of a device.
    let link = ["share", "link", "work", "--host", "box.test:7443", "--json"];
    let made = paired.here.phux(&link)?.json();
    let link = made["link"].as_str().ok_or("no link")?;
    let (_, secret) = link.split_once("#token=").ok_or("no secret")?;
    let mut viewer = dials(&web, &format!("phux.v1, phux.bearer.{secret}"))?;
    viewer.greet(Hello::new("a browser"));
    assert_eq!(viewer.host_view().sessions.len(), 1);
    let token = std::fs::read_to_string(paired.here.home.path().join("token"))?;
    let token = token.trim();
    assert!(dials(&web, &format!("phux.v1, phux.bearer.{token}")).is_err());

    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}
