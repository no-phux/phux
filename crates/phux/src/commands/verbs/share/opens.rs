//! Whether a browser would open a link: come as one, and see.

use std::net::{SocketAddr, TcpStream, ToSocketAddrs as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio_rustls::rustls::client::ResolvesClientCert;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::sign::CertifiedKey;
use tokio_rustls::rustls::version::TLS13;
use tokio_rustls::rustls::{ClientConfig, ClientConnection, Error, RootCertStore, SignatureScheme};

const WAIT: Duration = Duration::from_secs(3);

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Opens {
    Yes,
    /// Browsers don't trust the certificate there.
    Untrusted,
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
            Self::Untrusted => Some(
                "browsers refuse this link as it is: they don't trust the certificate there"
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
/// nothing more.
pub(super) fn opens(url: &str) -> Opens {
    let roots = webpki_roots::TLS_SERVER_ROOTS.iter().cloned().collect();
    shakes_hands(url, roots).unwrap_or_else(Opens::Unknown)
}

fn shakes_hands(url: &str, roots: RootCertStore) -> Result<Opens, String> {
    let said = |why: &dyn std::fmt::Display| why.to_string();
    let target = phux_dial::ws::WsTarget::parse(url).map_err(|why| said(&why))?;
    let name = ServerName::try_from(target.server_name.clone()).map_err(|why| said(&why))?;
    let mut tcp = connects(&target.server_name, target.port).map_err(|why| said(&why))?;

    let asked = Arc::new(Asked::default());
    let provider = Arc::new(phux_dial::tls::provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&TLS13])
        .map_err(|why| said(&why))?;
    let mut config = config
        .with_root_certificates(roots)
        .with_client_cert_resolver(Arc::<Asked>::clone(&asked));
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let mut tls = ClientConnection::new(Arc::new(config), name).map_err(|why| said(&why))?;
    while tls.is_handshaking() {
        let Err(why) = tls.complete_io(&mut tcp) else {
            continue;
        };
        let is_untrusted = why
            .get_ref()
            .and_then(|why| why.downcast_ref::<Error>())
            .is_some_and(|why| matches!(why, Error::InvalidCertificate(_)));
        return if is_untrusted {
            Ok(Opens::Untrusted)
        } else {
            Err(said(&why))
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

    use super::{Opens, TLS13, opens, shakes_hands};

    type Tested<T = ()> = Result<T, Box<dyn std::error::Error>>;

    /// Come to a server that has a certificate for `localhost`, and may ask for one.
    fn meets(asks: bool, trusts: bool) -> Tested<Opens> {
        let dir = tempfile::tempdir()?;
        let [pem, key] = ["pem", "key"].map(|end| dir.path().join(end));
        cert::ensure_self_signed(&pem, &key)?;
        let chain = cert::load_certs(&pem)?;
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
        let serves = std::thread::spawn(move || {
            let (mut tcp, _) = listener.accept()?;
            let mut tls = ServerConnection::new(config).map_err(std::io::Error::other)?;
            while tls.is_handshaking() {
                tls.complete_io(&mut tcp)?;
            }
            std::io::Result::Ok(())
        });
        let met = if trusts {
            shakes_hands(&url, roots)?
        } else {
            opens(&url)
        };
        // Its own end says nothing: who does not trust it hangs up.
        drop(serves.join());
        Ok(met)
    }

    #[test]
    fn it_sees_what_a_browser_would() -> Tested {
        assert_eq!(meets(false, true)?, Opens::Yes);
        assert_eq!(meets(true, true)?, Opens::AsksForOne);
        assert_eq!(meets(false, false)?, Opens::Untrusted);
        let nobody = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let met = opens(&format!("wss://127.0.0.1:{nobody}"));
        assert!(matches!(met, Opens::Unknown(_)), "{met:?}");
        Ok(())
    }
}
