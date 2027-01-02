//! Direct device-to-device connections over iroh, dialed by the server's
//! endpoint id (`docs/remote.md#direct-device-connections`).
//!
//! iroh finds the server by its public key, punches through both ends' NATs,
//! and falls back to n0's public relays when no direct path exists. Neither
//! iroh nor those relays is trusted with the session: every stream carries
//! the same end-to-end TLS session a relayed stream does, pinned to the
//! server's CA and presenting this device's workload identity, with the
//! bearer preamble written inside it ([`crate::quic::InnerTls`]). The iroh
//! hop itself uses [`crate::tls::provider`], so it prefers post-quantum key
//! exchange too.

use std::net::SocketAddr;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use iroh::endpoint::{Connection, ConnectionError, RecvStream, SendStream};
pub use iroh::{EndpointId, RelayUrl, SecretKey};
use phux_protocol::policy::{IROH_ALPN, QUIC_ALPN};
use tokio::io::AsyncWriteExt as _;

use crate::quic::{AUTH_FAILED_CODE, InnerTls, KEEP_ALIVE};
use crate::tls::{CertTrust, TlsClientIdentity};
use crate::{DialError, PlanRefusal};

/// The name the end-to-end session offers. The server's CA pin, not a name,
/// is what the client checks; an endpoint id (64 hex characters) is too long
/// for a DNS label.
pub const INNER_SERVER_NAME: &str = "iroh.phux.invalid";

/// How long a dial may take to find and reach the server: address lookup
/// and hole punching can take seconds before the relay path is used.
pub const DIAL_TIMEOUT: Duration = Duration::from_secs(30);

/// The `iroh://` scheme of an endpoint id address.
pub const SCHEME: &str = "iroh://";

/// How an endpoint finds and reaches its peers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Discovery {
    /// Publish and look up addresses through n0's DNS, and fall back to
    /// n0's public relays: what a real device uses.
    N0,
    /// No lookup and no relay: only the direct addresses a dial names. For
    /// tests that must not leave the machine.
    Local,
}

/// Everything needed to reach a server's iroh endpoint.
#[derive(Debug, Clone)]
pub struct IrohDial {
    /// The server's endpoint id: its public key.
    pub endpoint_id: EndpointId,
    /// Addresses to try directly besides any lookup finds; empty for a
    /// real device.
    pub direct: Vec<SocketAddr>,
    /// How to look the server up.
    pub discovery: Discovery,
    /// How long to look for the server before giving up: [`DIAL_TIMEOUT`].
    pub timeout: Duration,
    /// Raw bearer-token bytes, written inside the end-to-end session.
    pub token: Option<Vec<u8>>,
    /// The end-to-end session to the server.
    pub inner: InnerTls,
}

impl IrohDial {
    /// Plan a dial to `endpoint` (`iroh://ID` or the bare id), without I/O.
    ///
    /// # Errors
    ///
    /// A malformed endpoint id or token, or no server CA pin: the iroh hop
    /// authenticates only the server's key, so the session inside must be
    /// pinned.
    pub fn plan(
        endpoint: &str,
        token: Option<&str>,
        ca: Option<&str>,
        identity: TlsClientIdentity,
    ) -> Result<Self, PlanRefusal> {
        let endpoint_id = parse_endpoint_id(endpoint)?;
        let trust =
            CertTrust::from_pins(None, ca.map(str::to_owned)).ok_or(PlanRefusal::UnpinnedIroh)?;
        let token = token
            .map(crate::quic::parse_token_hex)
            .transpose()
            .map_err(|_| PlanRefusal::BadToken)?;
        Ok(Self {
            endpoint_id,
            direct: Vec::new(),
            discovery: Discovery::N0,
            timeout: DIAL_TIMEOUT,
            token,
            inner: InnerTls {
                trust,
                identity,
                server_name: INNER_SERVER_NAME.to_owned(),
            },
        })
    }
}

/// Parse an endpoint id, with or without the `iroh://` scheme.
///
/// # Errors
///
/// [`PlanRefusal::BadEndpointId`] when it is not an ed25519 public key in
/// hex or base32.
pub fn parse_endpoint_id(endpoint: &str) -> Result<EndpointId, PlanRefusal> {
    let id = endpoint.trim();
    let id = id.strip_prefix(SCHEME).unwrap_or(id).trim_end_matches('/');
    id.parse().map_err(|_| PlanRefusal::BadEndpointId)
}

/// The `iroh://ID` address of an endpoint id.
#[must_use]
pub fn address(id: &EndpointId) -> String {
    format!("{SCHEME}{id}")
}

/// Whether `endpoint` is an `iroh://` address.
#[must_use]
pub fn is_iroh(endpoint: &str) -> bool {
    endpoint.trim_start().starts_with(SCHEME)
}

/// A bound iroh endpoint using phux's post-quantum crypto.
///
/// `secret` fixes its id (a server's must stay stable; a client's may be
/// fresh), `alpns` are what it accepts (none for a client), `relays`
/// replaces n0's public relays when not empty, and `bind` pins its IPv4
/// socket (tests bind loopback).
///
/// # Errors
///
/// The socket cannot be bound.
pub async fn endpoint(
    discovery: Discovery,
    secret: Option<SecretKey>,
    alpns: Vec<Vec<u8>>,
    relays: &[iroh::RelayUrl],
    bind: Option<SocketAddr>,
) -> Result<iroh::Endpoint, DialError> {
    let policy = crate::network::MachinePolicy::read();
    policy.opaque("iroh", false).map_err(DialError::Io)?;
    if !alpns.is_empty() {
        policy.address(true, None).map_err(DialError::Io)?;
    }
    let mut builder = match discovery {
        Discovery::N0 => iroh::Endpoint::builder(iroh::endpoint::presets::N0),
        Discovery::Local => iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
            .relay_mode(iroh::RelayMode::Disabled),
    }
    .crypto_provider(Arc::new(crate::tls::provider()))
    .alpns(alpns)
    .transport_config(transport_config());
    if discovery == Discovery::N0 && !relays.is_empty() {
        builder = builder.relay_mode(iroh::RelayMode::custom(relays.iter().cloned()));
    }
    if let Some(secret) = secret {
        builder = builder.secret_key(secret);
    }
    if let Some(bind) = bind {
        builder = builder
            .clear_ip_transports()
            .bind_addr(bind)
            .map_err(|err| DialError::Connect(format!("iroh bind address {bind}: {err}")))?;
    }
    builder
        .bind()
        .await
        .map_err(|err| DialError::Connect(format!("bind iroh endpoint: {err}")))
}

/// The QUIC timings every phux transport shares.
fn transport_config() -> iroh::endpoint::QuicTransportConfig {
    let mut transport = iroh::endpoint::QuicTransportConfig::builder();
    transport = transport.keep_alive_interval(KEEP_ALIVE);
    if let Ok(idle) = crate::quic::IDLE_TIMEOUT.try_into() {
        transport = transport.max_idle_timeout(Some(idle));
    }
    transport.build()
}

/// The end-to-end session over one iroh stream.
pub type IrohStream = tokio_rustls::client::TlsStream<tokio::io::Join<RecvStream, SendStream>>;

/// The endpoint and connection a dial holds open: dropping the endpoint
/// ends the connection.
#[derive(Debug, Clone)]
pub struct IrohLink {
    /// This device's endpoint.
    pub endpoint: iroh::Endpoint,
    /// The connection to the server.
    pub connection: Connection,
    first: Arc<OnceLock<ConnectionError>>,
}

impl IrohLink {
    /// Keeps the first reason why it ends. Once the server has forgotten a
    /// connection that it closed, iroh has "reset" in its place, as quinn does
    /// ([`crate::quic::Ended`]): who was refused would hear of a lost connection.
    fn of(endpoint: iroh::Endpoint, connection: Connection) -> Self {
        let first = Arc::new(OnceLock::new());
        let (keeps, ends) = (Arc::clone(&first), connection.weak_handle().closed());
        tokio::spawn(async move {
            if let Some(closed) = ends.await {
                keeps.get_or_init(|| closed.reason);
            }
        });
        Self {
            endpoint,
            connection,
            first,
        }
    }

    /// Why it ended, once it has. If the refusal and the reset came in one go,
    /// it only knows of the reset.
    #[must_use]
    pub fn why(&self) -> Option<DialError> {
        if let Some(why) = self.first.get() {
            return Some(close_error(why));
        }
        let why = self.connection.close_reason()?;
        Some(close_error(self.first.get_or_init(|| why)))
    }

    /// Close the connection. The endpoint stays: every dial on this
    /// runtime shares it, and it delivers the close.
    pub fn close(&self) {
        self.connection.close(0_u32.into(), b"");
    }

    /// The round-trip estimate of the path in use.
    #[must_use]
    pub fn rtt(&self) -> Option<Duration> {
        self.connection
            .paths()
            .iter()
            .find(iroh::endpoint::Path::is_selected)
            .map(|path| path.rtt())
    }

    /// Whether the connection reaches the server directly rather than
    /// through a relay.
    #[must_use]
    pub fn is_direct(&self) -> bool {
        self.connection
            .paths()
            .iter()
            .any(|path| path.is_selected() && path.is_ip())
    }
}

/// The client endpoint this runtime's dials share, bound on first use.
///
/// iroh asks for one endpoint per application: a redial then reuses its
/// socket, relay connection, and path knowledge instead of starting cold.
/// The endpoints are held for the life of the process. iroh tasks run on
/// the runtime that bound them, so each runtime gets its own, and iroh
/// reports an endpoint dropped before an awaited close as an error.
async fn client_endpoint(discovery: Discovery) -> Result<iroh::Endpoint, DialError> {
    type Bound = Vec<(tokio::runtime::Id, Discovery, iroh::Endpoint)>;
    static BOUND: std::sync::Mutex<Bound> = std::sync::Mutex::new(Vec::new());
    crate::network::MachinePolicy::read()
        .opaque("iroh", false)
        .map_err(DialError::Io)?;
    let bound = || {
        BOUND
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    };
    let runtime = tokio::runtime::Handle::current().id();
    let held = bound()
        .iter()
        .find(|(id, kind, endpoint)| *id == runtime && *kind == discovery && !endpoint.is_closed())
        .map(|(_, _, endpoint)| endpoint.clone());
    if let Some(endpoint) = held {
        return Ok(endpoint);
    }
    let fresh = endpoint(discovery, None, Vec::new(), &[], None).await?;
    // A concurrent first dial may have bound one meanwhile; keep both.
    bound().push((runtime, discovery, fresh.clone()));
    Ok(fresh)
}

/// Dial the server for a terminal session: the end-to-end session offers
/// [`QUIC_ALPN`] and carries the bearer preamble.
///
/// # Errors
///
/// [`DialError::Unreachable`] when the server is not found within
/// [`IrohDial::timeout`], [`DialError::AuthorityChanged`] when it presents another
/// CA, and [`DialError::Connect`] otherwise.
pub async fn dial(d: &IrohDial) -> Result<(IrohLink, IrohStream), DialError> {
    let (link, mut stream) = dial_with_alpn(d, QUIC_ALPN).await?;
    if let Some(token) = &d.token {
        let len = u32::try_from(token.len())
            .map_err(|_| DialError::Connect("pairing token too long".to_owned()))?;
        let written = async {
            stream.write_all(&len.to_be_bytes()).await?;
            stream.write_all(token).await?;
            stream.flush().await
        }
        .await;
        written.map_err(|err| lost(&link, &err))?;
    }
    Ok((link, stream))
}

/// Dial the server and run the end-to-end session offering `alpn`
/// ([`phux_protocol::policy::ENROLL_ALPN`] for enrollment), writing nothing
/// inside it.
///
/// # Errors
///
/// As [`dial`].
pub async fn dial_with_alpn(
    d: &IrohDial,
    alpn: &[u8],
) -> Result<(IrohLink, IrohStream), DialError> {
    let endpoint = client_endpoint(d.discovery).await?;
    let addr = iroh::EndpointAddr::from_parts(
        d.endpoint_id,
        d.direct.iter().copied().map(iroh::TransportAddr::Ip),
    );
    let connected = tokio::time::timeout(d.timeout, endpoint.connect(addr, IROH_ALPN)).await;
    let connection = match connected {
        Ok(Ok(connection)) => connection,
        // iroh authenticates nothing phux relies on, so a failure to connect
        // (no address published, every path timed out) is the server being
        // unreachable. Refusals come from inside the end-to-end session.
        Ok(Err(err)) => {
            return Err(DialError::Unreachable(format!(
                "iroh connect to {}: {err}",
                d.endpoint_id.fmt_short()
            )));
        }
        Err(_) => {
            return Err(DialError::Unreachable(format!(
                "iroh endpoint {} not reached within {}s",
                d.endpoint_id.fmt_short(),
                d.timeout.as_secs()
            )));
        }
    };
    let link = IrohLink::of(endpoint, connection);
    let (send, recv) = link
        .connection
        .open_bi()
        .await
        .map_err(|err| close_error(&err))?;
    let stream = crate::quic::inner_session(tokio::io::join(recv, send), &d.inner, alpn, |err| {
        lost(&link, &err)
    })
    .await?;
    Ok((link, stream))
}

/// Enroll this device over iroh: one request inside the end-to-end session
/// under [`phux_protocol::policy::ENROLL_ALPN`]. Returns the issued PEM
/// chain unchecked; pass it to [`crate::enroll::check_issued_chain`].
///
/// # Errors
///
/// [`DialError::AuthRefused`] when the server refused the ticket or the
/// request, and the errors of [`dial`].
pub async fn enroll(
    d: &IrohDial,
    request: &phux_protocol::enroll::Request,
) -> Result<String, DialError> {
    enroll_observed(d, request, |_| {}).await
}

/// [`enroll`], observed as [`crate::enroll::enroll_observed`] is, from the
/// request on: reaching the server reports no phase.
///
/// # Errors
///
/// The same errors as [`enroll`].
pub async fn enroll_observed(
    d: &IrohDial,
    request: &phux_protocol::enroll::Request,
    observe: impl Fn(crate::enroll::EnrollPhase) + Sync,
) -> Result<String, DialError> {
    let encoded = request
        .encode()
        .map_err(|err| DialError::Connect(format!("enrollment request: {err}")))?;
    let (link, mut stream) = dial_with_alpn(d, phux_protocol::policy::ENROLL_ALPN).await?;
    let exchanged = crate::enroll::exchange_inside(&mut stream, &encoded, &observe).await;
    let exchanged =
        exchanged.map_err(|err| link.why().unwrap_or_else(|| crate::enroll::io_lost(err)));
    link.connection.close(0_u32.into(), b"done");
    let _ = tokio::time::timeout(crate::enroll::CLOSE_DRAIN, link.connection.closed()).await;
    crate::enroll::decoded(&exchanged?)
}

/// Classify a stream failure from the connection's close reason when it has
/// one.
fn lost(link: &IrohLink, err: &std::io::Error) -> DialError {
    link.why()
        .unwrap_or_else(|| DialError::Connect(format!("end-to-end TLS over iroh: {err}")))
}

/// Classify an iroh connection close like [`crate::quic::close_error`].
#[must_use]
pub fn close_error(err: &ConnectionError) -> DialError {
    match err {
        ConnectionError::ApplicationClosed(close)
            if close.error_code.into_inner() == u64::from(AUTH_FAILED_CODE) =>
        {
            DialError::AuthRefused("unauthorized".to_owned())
        }
        ConnectionError::TimedOut => DialError::Unreachable(err.to_string()),
        _ => DialError::Connect(err.to_string()),
    }
}

#[cfg(test)]
mod tests;
