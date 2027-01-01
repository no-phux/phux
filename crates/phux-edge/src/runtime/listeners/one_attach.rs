//! A QUIC door for one attach (`docs/ssh.md#attaching-over-ssh`, ADR-0120).
//!
//! `phux attach --ssh HOST` asks for one over ssh. It lets in only who has the
//! token that was made for it, and closes once nobody was connected through it
//! for its linger. An upgrade drops it.

use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use bytes::BytesMut;
use phux_protocol::v2::host::one_attach::Opened;
use thiserror::Error;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use super::Home;
use super::remote::remote_certificate;
use crate::auth::{ConnectionIdentity, ListenerToken};
use crate::runtime::workload_auth::WorkloadAuth;
use crate::transport::quic::{QuicAdmission, QuicBindError, QuicListener};
use crate::transport::tls::cert_fingerprint;
use crate::transport::{AcceptErrorDisposition, FrameReader, Incoming};

/// The linger of who asks for none.
///
/// Longer than a remote client's 60s reconnect window, so a laptop that
/// roams or sleeps briefly finds its door still open.
const DEFAULT_LINGER: Duration = Duration::from_secs(120);

/// The longest linger. More is clamped, so a door nobody uses cannot be held
/// open indefinitely.
const MAX_LINGER: Duration = Duration::from_secs(3600);

/// Why there is no door.
#[derive(Debug, Error)]
pub enum NoDoor {
    /// Only this computer's own programs come in.
    #[error(
        "nobody else is let in there: `[policy] mode = \"paired\"` in its config lets paired devices in"
    )]
    Local,
    /// The range is none.
    #[error("port range {min}-{max} must be within 1-65535 with the lower bound first")]
    WrongPorts {
        /// The lowest one.
        min: u16,
        /// The highest one.
        max: u16,
    },
    /// All of the range is taken.
    #[error("no free UDP port in {min}-{max}")]
    NoPort {
        /// The lowest one.
        min: u16,
        /// The highest one.
        max: u16,
    },
    /// Something else went wrong.
    #[error("{0}")]
    Failed(
        /// Why.
        String,
    ),
}

impl From<BindFailure> for NoDoor {
    fn from(why: BindFailure) -> Self {
        match why {
            BindFailure::RangeExhausted { min, max } => Self::NoPort { min, max },
            BindFailure::Bind(why) => Self::Failed(format!("could not bind QUIC: {why}")),
        }
    }
}

/// One that is open, and how to come in by it.
pub struct Door {
    /// At every address of this computer.
    pub port: u16,
    /// What its certificate has to be.
    pub cert_fingerprint: String,
    /// In hex.
    pub token: String,
    /// What the audit log calls whoever has the token.
    pub credential_id: String,
    /// How long it waits for somebody.
    pub linger_secs: u64,
}

impl From<Door> for Opened {
    fn from(door: Door) -> Self {
        Self {
            transport: "quic".to_owned(),
            port: door.port,
            cert_fingerprint: door.cert_fingerprint,
            token: door.token,
            credential_id: door.credential_id,
            linger_secs: door.linger_secs,
        }
    }
}

impl std::fmt::Debug for Door {
    /// Without the token.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Door")
            .field("port", &self.port)
            .field("credential_id", &self.credential_id)
            .finish_non_exhaustive()
    }
}

/// Open one to `home`, whose [`Home::stops`] is this door's alone: it fires
/// when the server stops, and closing the door fires it.
///
/// Who may ask for that is up to the caller.
pub fn open(
    home: impl Home + 'static,
    port_range: Option<(u16, u16)>,
    linger_secs: u32,
) -> Result<Door, NoDoor> {
    if let Some((min, max)) = port_range
        && (min == 0 || min > max)
    {
        return Err(NoDoor::WrongPorts { min, max });
    }
    let failed = |what: &str, why: &dyn std::fmt::Display| NoDoor::Failed(format!("{what}: {why}"));
    let linger = effective_linger(linger_secs);
    let env = home.env();
    let anywhere = SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0));
    let (cert, key) = remote_certificate(anywhere, "quic", &env).ok_or_else(|| {
        let why = "the TLS certificate could not be provisioned; see the server log";
        NoDoor::Failed(why.to_owned())
    })?;
    let cert_fingerprint = cert_fingerprint(&cert)
        .map_err(|why| failed("could not read the certificate fingerprint", &why))?;
    let (token, secret) =
        ListenerToken::mint().map_err(|why| failed("could not mint a token", &why))?;
    let token = Arc::new(token);
    // The same client verifier and live registry as the configured listener.
    // An authority that can't load opens no door that asks for a token alone.
    let workload = WorkloadAuth::for_posture(home.workload_mtls_required(), &env).map_err(|why| {
        warn!(error = %why, "no door for one attach: configured workload mTLS is unavailable");
        let why = "workload mTLS is configured but its authority could not be loaded; see the server log";
        NoDoor::Failed(why.to_owned())
    })?;
    let listener = bind_listener(port_range, |addr| {
        let records = workload.as_ref();
        let records = records.map(|auth| (&auth.roots, Arc::clone(&auth.registry)));
        let admission = QuicAdmission::Listener(Arc::clone(&token));
        QuicListener::with_admission(addr, &cert, &key, admission, records)
    })?;
    let bound = listener.local_addr();
    let port = bound.map_err(|why| failed("the bound port is unknown", &why))?;
    let port = port.port();
    let linger_secs = linger.as_secs();
    info!(
        port,
        linger_secs,
        credential = token.id(),
        "a door for one attach opened"
    );
    serve(home, listener, port, linger);
    Ok(Door {
        port,
        cert_fingerprint,
        token: hex::encode(secret),
        credential_id: token.id().to_owned(),
        linger_secs,
    })
}

/// The linger a request actually gets: the default for `0`, otherwise the
/// request clamped to [`MAX_LINGER`].
fn effective_linger(linger_secs: u32) -> Duration {
    if linger_secs == 0 {
        return DEFAULT_LINGER;
    }
    Duration::from_secs(u64::from(linger_secs)).min(MAX_LINGER)
}

/// Why no listener could be bound.
#[derive(Debug)]
enum BindFailure {
    /// Every port in the requested range was taken.
    RangeExhausted { min: u16, max: u16 },
    /// Binding failed for a reason other than a busy port.
    Bind(QuicBindError),
}

/// Bind on the wildcard address: any free port, or one from `range` tried
/// from a random starting point so concurrent attaches spread out.
fn bind_listener<L>(
    range: Option<(u16, u16)>,
    bind: impl Fn(SocketAddr) -> Result<L, QuicBindError>,
) -> Result<L, BindFailure> {
    let Some((min, max)) = range else {
        return bind_wildcard(0, &bind).map_err(BindFailure::Bind);
    };
    let span = u32::from(max - min) + 1;
    let start = random_below(span);
    for step in 0..span {
        let offset = u16::try_from((start + step) % span).unwrap_or(0);
        if let Ok(listener) = bind_wildcard(min + offset, &bind) {
            return Ok(listener);
        }
    }
    Err(BindFailure::RangeExhausted { min, max })
}

/// Bind `[::]:port`, which serves IPv4 too on the dual-stack default of
/// Linux and macOS, falling back to `0.0.0.0:port` on a host without IPv6.
fn bind_wildcard<L>(
    port: u16,
    bind: &impl Fn(SocketAddr) -> Result<L, QuicBindError>,
) -> Result<L, QuicBindError> {
    bind(SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)))
        .or_else(|_| bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, port))))
}

/// A uniform-enough offset in `0..span` for spreading port choices. Not a
/// secret, so a failed CSPRNG read degrades to `0` rather than refusing.
fn random_below(span: u32) -> u32 {
    let mut bytes = [0u8; 4];
    if getrandom::fill(&mut bytes).is_err() {
        return 0;
    }
    u32::from_ne_bytes(bytes) % span.max(1)
}

/// Serve `listener` until it has gone unused for `linger`, or the server
/// stops.
fn serve(home: impl Home + 'static, listener: QuicListener, port: u16, linger: Duration) {
    let (live, is_live) = watch::channel(0usize);
    let tracked = Tracked {
        inner: listener,
        live: Arc::new(live),
    };
    tokio::task::spawn_local(async move {
        let stops = home.stops();
        let accept = async {
            let result = home.accept(&tracked).await;
            stops.cancel();
            result
        };
        let close = async {
            let reason = close_when_idle(is_live, linger, stops).await;
            stops.cancel();
            reason
        };
        let (result, reason) = tokio::join!(accept, close);
        match result {
            Ok(()) => info!(port, ?reason, "a door for one attach closed"),
            Err(why) => warn!(port, error = %why, "a door for one attach failed"),
        }
    });
}

/// Why a door closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CloseReason {
    /// Nobody used it for its whole linger.
    Idle,
    /// The server is shutting down, or the accept loop ended.
    Cancelled,
}

/// Resolve once `live` has read zero for `linger` without interruption, or
/// when `token` is cancelled.
///
/// The idle clock restarts whenever the count changes while it is zero,
/// which only happens when a last connection leaves, so the linger is always
/// measured from the moment the listener last became unused.
async fn close_when_idle(
    mut live: watch::Receiver<usize>,
    linger: Duration,
    token: &CancellationToken,
) -> CloseReason {
    loop {
        let idle = *live.borrow_and_update() == 0;
        tokio::select! {
            () = token.cancelled() => return CloseReason::Cancelled,
            () = tokio::time::sleep(linger), if idle => return CloseReason::Idle,
            changed = live.changed() => {
                if changed.is_err() {
                    return CloseReason::Cancelled;
                }
            }
        }
    }
}

/// An [`Incoming`] that counts the connections it has handed out and still
/// has open, so the listener knows when it has become unused.
struct Tracked<L> {
    inner: L,
    live: Arc<watch::Sender<usize>>,
}

impl<L: Incoming> Incoming for Tracked<L> {
    type Reader = TrackedReader<L::Reader>;
    type Writer = L::Writer;

    async fn accept(&self) -> io::Result<(Self::Reader, Self::Writer, ConnectionIdentity)> {
        let (reader, writer, identity) = self.inner.accept().await?;
        self.live.send_modify(|count| *count += 1);
        let reader = TrackedReader {
            inner: reader,
            _live: LiveGuard(Arc::clone(&self.live)),
        };
        Ok((reader, writer, identity))
    }

    fn accept_error_disposition(&self, error: &io::Error) -> AcceptErrorDisposition {
        self.inner.accept_error_disposition(error)
    }

    fn accept_errors_are_fatal(&self) -> bool {
        self.inner.accept_errors_are_fatal()
    }

    fn transport_type(&self) -> phux_protocol::policy::TransportType {
        self.inner.transport_type()
    }

    fn kind(&self) -> &'static str {
        self.inner.kind()
    }
}

/// Decrements the live count when the connection's reader is dropped, which
/// happens exactly once, when its client task ends.
struct LiveGuard(Arc<watch::Sender<usize>>);

impl Drop for LiveGuard {
    fn drop(&mut self) {
        self.0.send_modify(|count| *count = count.saturating_sub(1));
    }
}

/// A connection reader that holds its listener's [`LiveGuard`].
struct TrackedReader<R> {
    inner: R,
    _live: LiveGuard,
}

impl<R: FrameReader> FrameReader for TrackedReader<R> {
    async fn read_frame_capped(&mut self, max_len: u32) -> io::Result<Option<BytesMut>> {
        self.inner.read_frame_capped(max_len).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linger_defaults_and_clamps() {
        assert_eq!(effective_linger(0), DEFAULT_LINGER);
        assert_eq!(effective_linger(5), Duration::from_secs(5));
        assert_eq!(effective_linger(u32::MAX), MAX_LINGER);
    }

    #[test]
    fn a_range_binds_inside_it_and_reports_exhaustion() {
        let tried = std::cell::RefCell::new(Vec::new());
        let bound = bind_listener(Some((40000, 40009)), |addr| {
            tried.borrow_mut().push(addr.port());
            Ok(addr.port())
        })
        .expect("the first port binds");
        assert!((40000..=40009).contains(&bound));

        let exhausted = bind_listener::<u16>(Some((40000, 40003)), |_| {
            Err(QuicBindError::Io(io::Error::from(io::ErrorKind::AddrInUse)))
        })
        .unwrap_err();
        assert!(matches!(
            exhausted,
            BindFailure::RangeExhausted {
                min: 40000,
                max: 40003
            }
        ));
    }

    #[test]
    fn ipv6_failure_falls_back_to_ipv4() {
        let bound = bind_listener(None, |addr| {
            if addr.is_ipv6() {
                Err(QuicBindError::Io(io::Error::from(
                    io::ErrorKind::AddrNotAvailable,
                )))
            } else {
                Ok(addr)
            }
        })
        .expect("ipv4 fallback");
        assert_eq!(bound, SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)));
    }

    #[tokio::test(start_paused = true)]
    async fn a_live_connection_holds_it_open_and_the_clock_restarts_on_leave() {
        let (tx, rx) = watch::channel(0usize);
        let token = CancellationToken::new();
        let started = tokio::time::Instant::now();
        let driver = async {
            tokio::time::sleep(Duration::from_secs(20)).await;
            tx.send_modify(|count| *count += 1);
            // Held far past the linger: an attached client never times out.
            tokio::time::sleep(Duration::from_secs(300)).await;
            tx.send_modify(|count| *count -= 1);
        };
        let (reason, ()) =
            tokio::join!(close_when_idle(rx, Duration::from_secs(30), &token), driver);
        assert_eq!(reason, CloseReason::Idle);
        // 20s idle + 300s attached + a full 30s linger after the last leave.
        assert_eq!(started.elapsed(), Duration::from_secs(350));
    }

    #[tokio::test(start_paused = true)]
    async fn cancellation_closes_it_immediately() {
        let (_tx, rx) = watch::channel(1usize);
        let token = CancellationToken::new();
        token.cancel();
        let reason = close_when_idle(rx, Duration::from_secs(30), &token).await;
        assert_eq!(reason, CloseReason::Cancelled);
    }
}
