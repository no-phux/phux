//! Whether a browser would open a link: come as one, and see.

use std::net::{SocketAddr, TcpStream, ToSocketAddrs as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use phux_dial::TlsClientIdentity;
use phux_dial::tls::{CertTrust, client_config_with_identity};
use tokio_rustls::rustls::client::ResolvesClientCert;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::sign::CertifiedKey;
use tokio_rustls::rustls::version::TLS13;
use tokio_rustls::rustls::{
    CertificateError, ClientConfig, ClientConnection, Error, RootCertStore, SignatureScheme,
};

const WAIT: Duration = Duration::from_secs(3);

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Opens {
    Yes,
    /// Browsers don't trust the certificate there.
    Untrusted,
    /// Nor do they know who issued it. It is good apart from that.
    UnknownIssuer,
    /// It is the one of `[browser]`, and no public authority made it.
    WhereKnown,
    /// It is trusted, but whoever answers asks for one of the browser, which
    /// gives up then.
    AsksForOne,
    /// Nobody could be asked from here.
    Unknown(String),
}

impl Opens {
    /// What to tell whoever made the link.
    pub(super) fn why_not(&self) -> Option<String> {
        match self {
            Self::Yes => None,
            Self::Untrusted | Self::UnknownIssuer => Some(
                "browsers refuse this link as it is: they don't trust the certificate there"
                    .to_owned(),
            ),
            Self::WhereKnown => Some(
                "only browsers that trust the issuer of your certificate open this link, such as \
                 those that your company set up"
                    .to_owned(),
            ),
            Self::AsksForOne => Some(
                "browsers refuse this link as it is: what answers there asks for a certificate \
                 of theirs"
                    .to_owned(),
            ),
            Self::Unknown(why) => Some(format!(
                "whether a browser opens this link can't be seen from here: {why}"
            )),
        }
    }
}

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

/// Shake hands with what is at this `wss://` URL as a browser does, and say
/// nothing more. `pin` is the fingerprint of a certificate of one's own, which
/// some browsers may trust.
pub(crate) fn opens(url: &str, pin: Option<String>) -> Opens {
    let roots = webpki_roots::TLS_SERVER_ROOTS.iter().cloned().collect();
    let met = trusts(roots).and_then(|config| shakes_hands(url, config));
    let met = met.unwrap_or_else(Opens::Unknown);
    match pin {
        Some(pin) if met == Opens::UnknownIssuer => where_known(url, pin),
        _ => met,
    }
}

/// Whether what is there is the certificate with this fingerprint.
fn where_known(url: &str, pin: String) -> Opens {
    let pinned =
        client_config_with_identity(&CertTrust::Pinned(pin), &TlsClientIdentity::None, None);
    let pinned = pinned.map_err(|why| why.to_string());
    match pinned.and_then(|config| shakes_hands(url, config)) {
        Ok(Opens::Yes) => Opens::WhereKnown,
        Ok(met) => met,
        Err(_) => Opens::UnknownIssuer,
    }
}

fn trusts(roots: RootCertStore) -> Result<ClientConfig, String> {
    let provider = Arc::new(phux_dial::tls::provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&TLS13])
        .map_err(|why| why.to_string())?;
    Ok(config.with_root_certificates(roots).with_no_client_auth())
}

fn shakes_hands(url: &str, mut config: ClientConfig) -> Result<Opens, String> {
    let said = |why: &dyn std::fmt::Display| why.to_string();
    let target = phux_dial::ws::WsTarget::parse(url).map_err(|why| said(&why))?;
    let name = ServerName::try_from(target.server_name.clone()).map_err(|why| said(&why))?;
    let mut tcp = connects(&target.server_name, target.port).map_err(|why| said(&why))?;

    let asked = Arc::new(Asked::default());
    config.client_auth_cert_resolver = Arc::<Asked>::clone(&asked);
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let mut tls = ClientConnection::new(Arc::new(config), name).map_err(|why| said(&why))?;
    while tls.is_handshaking() {
        let Err(why) = tls.complete_io(&mut tcp) else {
            continue;
        };
        let refused = why.get_ref().and_then(|why| why.downcast_ref::<Error>());
        return match refused {
            Some(Error::InvalidCertificate(CertificateError::UnknownIssuer)) => {
                Ok(Opens::UnknownIssuer)
            }
            Some(Error::InvalidCertificate(_)) => Ok(Opens::Untrusted),
            _ => Err(said(&why)),
        };
    }
    Ok(if asked.0.load(Ordering::Relaxed) {
        Opens::AsksForOne
    } else {
        Opens::Yes
    })
}

/// To the first address of that name that answers.
fn connects(host: &str, port: u16) -> std::io::Result<TcpStream> {
    let mut last = std::io::Error::from(std::io::ErrorKind::NotFound);
    let found: Vec<SocketAddr> = (host, port).to_socket_addrs()?.collect();
    for at in found {
        match TcpStream::connect_timeout(&at, WAIT) {
            Ok(tcp) => {
                tcp.set_read_timeout(Some(WAIT))?;
                tcp.set_write_timeout(Some(WAIT))?;
                return Ok(tcp);
            }
            Err(why) => last = why,
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::Arc;

    use phux_dial::cert;
    use tokio_rustls::rustls::server::WebPkiClientVerifier;
    use tokio_rustls::rustls::{RootCertStore, ServerConfig, ServerConnection};

    use super::{Opens, TLS13, opens, shakes_hands, trusts, where_known};

    type Tested<T = ()> = Result<T, Box<dyn std::error::Error>>;
    type Made = rcgen::CertifiedKey<rcgen::KeyPair>;
    type Comes = fn(&str, RootCertStore, String) -> Opens;

    /// Come to a server that has a certificate for `localhost`, and may ask for one.
    /// `comes` is given its URL, its certificate and the fingerprint of that.
    fn meets(asks: bool, comes: Comes) -> Tested<Opens> {
        let made = rcgen::generate_simple_self_signed(["localhost".to_owned()])?;
        shows(&made, asks, comes)
    }

    /// A certificate whose time is over.
    fn expired() -> Tested<Made> {
        let mut params = rcgen::CertificateParams::new(["localhost".to_owned()])?;
        params.not_after = rcgen::date_time_ymd(2020, 1, 1);
        let signing_key = rcgen::KeyPair::generate()?;
        let cert = params.self_signed(&signing_key)?;
        Ok(Made { cert, signing_key })
    }

    fn shows(made: &Made, asks: bool, comes: Comes) -> Tested<Opens> {
        let dir = tempfile::tempdir()?;
        let [pem, key] = ["pem", "key"].map(|end| dir.path().join(end));
        cert::write_pair(
            &pem,
            &key,
            &made.cert.pem(),
            &made.signing_key.serialize_pem(),
        )?;
        let chain = cert::load_certs(&pem)?;
        let pin = cert::cert_fingerprint(&pem)?;
        let mut roots = RootCertStore::empty();
        roots.add(chain[0].clone())?;
        let provider = Arc::new(phux_dial::tls::provider());
        let config = ServerConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&TLS13])?;
        let config = if asks {
            let known = Arc::new(roots.clone());
            let judge = WebPkiClientVerifier::builder_with_provider(known, provider);
            config.with_client_cert_verifier(judge.allow_unauthenticated().build()?)
        } else {
            config.with_no_client_auth()
        };
        let config = Arc::new(config.with_single_cert(chain, cert::load_key(&key)?)?);
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("wss://localhost:{}", listener.local_addr()?.port());
        // It ends with the test. Who does not trust it hangs up, and may come again.
        std::thread::spawn(move || {
            for mut tcp in listener.incoming().flatten() {
                let Ok(mut tls) = ServerConnection::new(config.clone()) else {
                    return;
                };
                while tls.is_handshaking() && tls.complete_io(&mut tcp).is_ok() {}
            }
        });
        Ok(comes(&url, roots, pin))
    }

    #[test]
    fn it_sees_what_a_browser_would() -> Tested {
        let trusting = |url: &str, roots, _| {
            let met = trusts(roots).and_then(|config| shakes_hands(url, config));
            met.unwrap_or_else(Opens::Unknown)
        };
        assert_eq!(meets(false, trusting)?, Opens::Yes);
        assert_eq!(meets(true, trusting)?, Opens::AsksForOne);
        let unknown = Opens::UnknownIssuer;
        assert_eq!(meets(false, |url, _, _| opens(url, None))?, unknown);
        // The certificate of a company, or another than the settings name.
        let known = |url: &str, _, pin| where_known(url, pin);
        assert_eq!(meets(false, known)?, Opens::WhereKnown);
        assert_eq!(meets(true, known)?, Opens::AsksForOne);
        let other = |url: &str, _, _| where_known(url, "00".repeat(32));
        assert_eq!(meets(false, other)?, unknown);
        let own = |url: &str, _, pin| opens(url, Some(pin));
        assert_eq!(meets(false, own)?, Opens::WhereKnown);
        assert_eq!(shows(&expired()?, false, own)?, Opens::Untrusted);
        let nobody = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let met = opens(&format!("wss://127.0.0.1:{nobody}"), None);
        assert!(matches!(met, Opens::Unknown(_)), "{met:?}");
        Ok(())
    }
}
