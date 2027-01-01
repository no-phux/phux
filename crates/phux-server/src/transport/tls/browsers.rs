//! A second certificate, which browsers trust, on the port that phux has
//! (`docs/remote-reference.md#a-certificate-that-browsers-trust`).
//!
//! Devices pinned the server's own certificate, also when they dial the name
//! that this one is for. So it goes only to who asks for that name *and* offers
//! `http/1.1`, as browsers and other web programs do and no phux does. They are
//! asked for no certificate of their own, since a browser gives up then. That
//! lets nobody in: the upgrade takes only a link or a guest's tab without one.

use std::sync::Arc;
use std::time::Duration;

use phux_config::BrowserCertificate;
use phux_dial::cert;
use rustls::ServerConfig;
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use rustls::server::{ClientHello, ParsedCertificate};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use tokio_util::task::AbortOnDropHandle;

use super::TlsError;

const HTTP: &[u8] = b"http/1.1";

/// How often two files are read again: whoever renews them tells nobody.
const FILES_AGAIN: Duration = Duration::from_secs(60);

/// How often Tailscale is asked. It renews by itself, weeks before the end.
const TAILSCALE_AGAIN: Duration = Duration::from_hours(12);

/// How soon Tailscale is asked again when it had none. The authority behind it
/// takes only a few orders an hour.
const TAILSCALE_RETRY: Duration = Duration::from_mins(15);

/// A chain and its key.
type Pair = (Vec<CertificateDer<'static>>, PrivateKeyDer<'static>);

struct Ready {
    chain: Vec<CertificateDer<'static>>,
    config: Arc<ServerConfig>,
}

impl Ready {
    fn of((chain, key): Pair) -> Result<Self, TlsError> {
        let none = || TlsError::NoCerts("the browser certificate".to_owned());
        ParsedCertificate::try_from(chain.first().ok_or_else(none)?)?;
        let provider = Arc::new(phux_dial::tls::provider());
        let mut config = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_no_client_auth()
            .with_single_cert(chain.clone(), key)?;
        config.alpn_protocols = vec![HTTP.to_vec()];
        let config = Arc::new(config);
        Ok(Self { chain, config })
    }

    fn is_for(&self, name: &str) -> bool {
        let Ok(name) = ServerName::try_from(name) else {
            return false;
        };
        let leaf = self.chain.first();
        leaf.and_then(|leaf| ParsedCertificate::try_from(leaf).ok())
            .is_some_and(|leaf| rustls::client::verify_server_name(&leaf, &name).is_ok())
    }
}

/// The certificate that browsers get now, if there is one.
#[derive(Default)]
struct Shown(watch::Sender<Option<Arc<Ready>>>);

impl Shown {
    fn now(&self) -> Option<Arc<Ready>> {
        self.0.borrow().clone()
    }

    /// What a client gets that says this, or `None` for the server's own.
    fn to(&self, hello: &ClientHello<'_>) -> Option<Arc<ServerConfig>> {
        let name = hello.server_name()?;
        if !hello.alpn()?.any(|protocol| protocol == HTTP) {
            return None;
        }
        let ready = self.now().filter(|ready| ready.is_for(name))?;
        Some(Arc::clone(&ready.config))
    }

    /// Whether it is this one, with the same certificates behind it.
    fn has(&self, chain: &[CertificateDer<'_>]) -> bool {
        self.now().is_some_and(|ready| ready.chain == chain)
    }

    /// Take a pair. One that is no good leaves the last in its place.
    fn take(&self, pair: Pair) -> Result<(), TlsError> {
        let ready = Arc::new(Ready::of(pair)?);
        self.0.send_replace(Some(ready));
        Ok(())
    }
}

/// The certificate for browsers of one listener, kept new while that lives.
pub(crate) struct Browsers {
    shown: Arc<Shown>,
    _renews: AbortOnDropHandle<()>,
}

impl Browsers {
    /// Get the certificate now and again. The listener does not wait for it,
    /// and is as without one until then.
    pub(crate) fn from(source: BrowserCertificate) -> Self {
        let shown = Arc::new(Shown::default());
        let renews = tokio::spawn(renews(Arc::clone(&shown), source));
        Self {
            shown,
            _renews: AbortOnDropHandle::new(renews),
        }
    }

    /// See [`Shown::to`].
    pub(crate) fn config_for(&self, hello: &ClientHello<'_>) -> Option<Arc<ServerConfig>> {
        self.shown.to(hello)
    }
}

async fn renews(shown: Arc<Shown>, source: BrowserCertificate) {
    // A runtime waits at its end for what blocks, so that has to end with this.
    let ended = CancellationToken::new();
    let _ends = ended.clone().drop_guard();
    let mut last = None;
    loop {
        let (from, to, ended) = (source.clone(), Arc::clone(&shown), ended.clone());
        let taken =
            tokio::task::spawn_blocking(move || renew(&from, &to, &|| ended.is_cancelled())).await;
        let taken = taken.unwrap_or_else(|why| Err(why.to_string()));
        let again = match (&source, &taken) {
            (BrowserCertificate::Files { .. }, _) => FILES_AGAIN,
            (BrowserCertificate::Tailscale, Ok(_)) => TAILSCALE_AGAIN,
            (BrowserCertificate::Tailscale, Err(_)) => TAILSCALE_RETRY,
        };
        if matches!(taken, Ok(true)) {
            tracing::info!("browsers get a new certificate");
        }
        // The same trouble again is no news.
        let trouble = taken.err();
        if let Some(why) = trouble.as_ref().filter(|why| last.as_ref() != Some(*why)) {
            tracing::warn!(%why, "no new certificate for browsers");
        }
        last = trouble;
        tokio::time::sleep(again).await;
    }
}

/// Read the certificate, and take it when it is another. Whether it was.
/// Tailscale is not waited for once `is_unwanted` says so.
fn renew(
    source: &BrowserCertificate,
    shown: &Shown,
    is_unwanted: &dyn Fn() -> bool,
) -> Result<bool, String> {
    let pair = match source {
        BrowserCertificate::Files { cert, key } => {
            let chain = cert::load_certs(cert);
            let chain = chain.map_err(|why| format!("{}: {why}", cert.display()))?;
            if shown.has(&chain) {
                return Ok(false);
            }
            let of_key = |why| format!("{}: {why}", key.display());
            (chain, cert::load_key(key).map_err(of_key)?)
        }
        BrowserCertificate::Tailscale => {
            let made = phux_config::tailnet::certificate(is_unwanted)?;
            // Why it can't be read says nothing of what is in it.
            pair_in(made.pem.as_bytes()).map_err(|why| format!("for {}: {why}", made.name))?
        }
    };
    if shown.has(&pair.0) {
        return Ok(false);
    }
    shown.take(pair).map_err(|why| why.to_string())?;
    Ok(true)
}

/// The chain and the key that are in one PEM text.
fn pair_in(pem: &[u8]) -> Result<Pair, rustls::pki_types::pem::Error> {
    let chain = CertificateDer::pem_slice_iter(pem).collect::<Result<_, _>>()?;
    Ok((chain, PrivateKeyDer::from_pem_slice(pem)?))
}

#[cfg(test)]
mod tests;
