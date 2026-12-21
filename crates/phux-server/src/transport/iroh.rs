//! Direct device-to-device connections over iroh
//! (`docs/remote.md#direct-device-connections`).
//!
//! The server binds an iroh endpoint under a key kept in its state directory,
//! so its endpoint id (the address a paired device dials) survives restarts.
//! iroh finds the server by that id, punches through NATs, and falls back to
//! n0's public relays when no direct path exists. Neither iroh nor a relay is
//! trusted: every stream is admitted exactly as a relayed consumer is
//! ([`crate::connector`]): its first byte must open the end-to-end TLS
//! session pinned to this server's CA, and its bearer preamble rides inside.

use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use phux_dial::iroh::{Discovery, EndpointId, RelayUrl, SecretKey};
use phux_protocol::policy::{IROH_ALPN, TransportType};
use tokio::io::AsyncReadExt as _;
use tokio::sync::{Mutex, mpsc};
use tracing::{debug, info};

use crate::connector::{
    BridgedConsumer, BridgedReader, BridgedWriter, InnerAdmission, admit_inner, refused,
};
use crate::transport::inner_tls::{InnerTls, TLS_HANDSHAKE};
use crate::transport::quic::AUTH_FAILED_CODE;

/// Streams accepted but not yet admitted, across every connection. A full
/// queue holds back further streams, not other connections' handshakes.
const PENDING_STREAMS: usize = 64;

/// One accepted stream and the connection that opened it.
type Opened = (
    iroh::endpoint::SendStream,
    iroh::endpoint::RecvStream,
    iroh::endpoint::Connection,
);

/// The server's iroh endpoint as an `Incoming` source.
pub(crate) struct IrohIncoming {
    endpoint: iroh::Endpoint,
    streams: Mutex<mpsc::Receiver<Opened>>,
    consumer_tokens: Arc<crate::auth::ReloadingTokenStore>,
    inner: Arc<InnerTls>,
    admissions: crate::transport::Admissions<BridgedConsumer>,
    refusals: Arc<crate::transport::RefusalWarnings>,
}

impl IrohIncoming {
    /// Bind the endpoint under `secret` and start accepting connections.
    ///
    /// # Errors
    ///
    /// The endpoint cannot be bound.
    pub(crate) async fn bind(
        secret: SecretKey,
        discovery: Discovery,
        relays: &[RelayUrl],
        bind: Option<SocketAddr>,
        consumer_tokens: Arc<crate::auth::ReloadingTokenStore>,
        inner: Arc<InnerTls>,
    ) -> Result<Self, phux_dial::DialError> {
        let endpoint = phux_dial::iroh::endpoint(
            discovery,
            Some(secret),
            vec![IROH_ALPN.to_vec()],
            relays,
            bind,
        )
        .await?;
        let (opened, streams) = mpsc::channel(PENDING_STREAMS);
        tokio::spawn(accept_connections(endpoint.clone(), opened));
        Ok(Self {
            endpoint,
            streams: Mutex::new(streams),
            consumer_tokens,
            inner,
            admissions: crate::transport::Admissions::new(),
            refusals: Arc::new(crate::transport::RefusalWarnings::new()),
        })
    }

    /// The id a device dials.
    pub(crate) fn id(&self) -> EndpointId {
        self.endpoint.id()
    }

    /// Close every connection and the endpoint.
    pub(crate) async fn close(&self) {
        self.endpoint.close().await;
    }
}

/// Accept connections, and every bidirectional stream each opens, until
/// the endpoint closes.
async fn accept_connections(endpoint: iroh::Endpoint, opened: mpsc::Sender<Opened>) {
    while let Some(incoming) = endpoint.accept().await {
        let opened = opened.clone();
        tokio::spawn(async move {
            let connection = match incoming.await {
                Ok(connection) => connection,
                Err(error) => {
                    debug!(%error, "iroh handshake failed");
                    return;
                }
            };
            debug!(peer = %connection.remote_id().fmt_short(), "iroh connection");
            while let Ok((send, recv)) = connection.accept_bi().await {
                if opened.send((send, recv, connection.clone())).await.is_err() {
                    return;
                }
            }
        });
    }
}

impl crate::transport::Incoming for IrohIncoming {
    type Reader = BridgedReader;
    type Writer = BridgedWriter;

    fn transport_type(&self) -> TransportType {
        TransportType::Quic
    }

    /// Streams authenticate concurrently: anyone who knows the endpoint id
    /// can open one, so a stalled one must not hold every other behind its
    /// deadline.
    async fn accept(&self) -> io::Result<BridgedConsumer> {
        self.admissions
            .next(|| async {
                let (send, recv, connection) = self
                    .streams
                    .lock()
                    .await
                    .recv()
                    .await
                    .ok_or_else(|| io::Error::other("the iroh endpoint closed"))?;
                let admission = admit(
                    send,
                    recv,
                    connection,
                    Arc::clone(&self.consumer_tokens),
                    Arc::clone(&self.inner),
                    Arc::clone(&self.refusals),
                );
                Ok(Box::pin(async move { admission.await.map(Ok) })
                    as crate::transport::Admission<BridgedConsumer>)
            })
            .await
    }

    fn accept_errors_are_fatal(&self) -> bool {
        true
    }

    fn kind(&self) -> &'static str {
        "iroh"
    }
}

/// Admit one stream: the end-to-end session its first byte must open, then
/// its bearer preamble inside it. A refusal closes the connection with the
/// QUIC listener's auth-failed code, so the device says it was refused
/// rather than that the connection dropped.
async fn admit(
    mut send: iroh::endpoint::SendStream,
    mut recv: iroh::endpoint::RecvStream,
    connection: iroh::endpoint::Connection,
    consumer_tokens: Arc<crate::auth::ReloadingTokenStore>,
    inner: Arc<InnerTls>,
    refusals: Arc<crate::transport::RefusalWarnings>,
) -> Option<BridgedConsumer> {
    let peer = connection.remote_id().fmt_short();
    let mut first = [0_u8; 1];
    let read_first = tokio::time::timeout(
        crate::transport::HANDSHAKE_DEADLINE,
        recv.read_exact(&mut first),
    )
    .await;
    if !matches!(read_first, Ok(Ok(()))) || first[0] != TLS_HANDSHAKE {
        refused(
            &refusals,
            &peer,
            "no end-to-end TLS session opened the stream",
        );
        let _ = send.reset(AUTH_FAILED_CODE.into());
        let _ = recv.stop(AUTH_FAILED_CODE.into());
        connection.close(AUTH_FAILED_CODE.into(), b"refused");
        return None;
    }
    let io = tokio::io::join(std::io::Cursor::new(first).chain(recv), send);
    let admission = admit_inner(&inner, io, &peer, None, consumer_tokens, &refusals).await;
    if matches!(admission, InnerAdmission::Refused) {
        connection.close(AUTH_FAILED_CODE.into(), b"refused");
    }
    admission.consumer()
}

/// Where and how the server's iroh endpoint listens.
#[derive(Debug, Clone)]
pub struct IrohListen {
    /// How the endpoint publishes itself and reaches peers.
    pub discovery: Discovery,
    /// The IPv4 socket to bind, or `None` for any.
    pub bind: Option<SocketAddr>,
    /// The key file; `None` uses [`secret_path`] under the state directory.
    pub secret: Option<PathBuf>,
    /// The relays it uses in place of n0's public ones (`[iroh] relays`);
    /// empty for n0's.
    pub relays: Vec<RelayUrl>,
}

impl IrohListen {
    /// What a real server uses: n0's address lookup and relays, any port,
    /// and the key under its state directory.
    #[must_use]
    pub const fn public() -> Self {
        Self {
            discovery: Discovery::N0,
            bind: None,
            secret: None,
            relays: Vec::new(),
        }
    }
}

/// Parse `[iroh] relays`.
///
/// # Errors
///
/// The first entry that is not a relay URL, named.
pub fn relay_urls(relays: &[String]) -> Result<Vec<RelayUrl>, String> {
    relays
        .iter()
        .map(|url| {
            url.parse()
                .map_err(|err| format!("[iroh] relays: {url:?} is not a relay URL: {err}"))
        })
        .collect()
}

/// Where the server keeps its iroh key, under its state directory.
#[must_use]
pub fn secret_path(state_dir: &Path) -> PathBuf {
    state_dir.join("iroh").join("secret.key")
}

/// The server's iroh key at `path`, created owner-only on first use so the
/// endpoint id survives restarts.
///
/// # Errors
///
/// The file cannot be read or written, another account could read or
/// replace it, or it does not hold a key.
pub fn load_or_create_secret(path: &Path) -> Result<SecretKey, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            phux_dial::secret_file::check(
                path,
                phux_dial::secret_file::SecretFile::OwnerOnlyToken,
            )?;
            text.trim()
                .parse()
                .map_err(|_| format!("iroh key {} does not hold a key", path.display()))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let secret = SecretKey::generate();
            write_secret(path, &secret)?;
            info!(path = %path.display(), "created this server's iroh key");
            Ok(secret)
        }
        Err(error) => Err(format!("read iroh key {}: {error}", path.display())),
    }
}

/// The endpoint id of the key at `path`, without creating one.
///
/// # Errors
///
/// As [`load_or_create_secret`], or no key yet.
pub fn endpoint_id(path: &Path) -> Result<EndpointId, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("read iroh key {}: {error}", path.display()))?;
    let secret: SecretKey = text
        .trim()
        .parse()
        .map_err(|_| format!("iroh key {} does not hold a key", path.display()))?;
    Ok(secret.public())
}

fn write_secret(path: &Path, secret: &SecretKey) -> Result<(), String> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let fail = |error: io::Error| format!("write iroh key {}: {error}", path.display());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    // Written beside the key, then linked into place: a crash mid-write
    // leaves no half key to refuse forever, and a link never replaces one.
    let temp = path.with_extension(format!("key.{}.tmp", std::process::id()));
    let written = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        file.write_all(hex::encode(secret.to_bytes()).as_bytes())?;
        file.sync_all()?;
        std::fs::hard_link(&temp, path)
    })();
    let _ = std::fs::remove_file(&temp);
    written.map_err(fail)
}

#[cfg(test)]
mod tests;
