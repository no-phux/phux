//! Assemble configured and automatically detected server accept loops.

use crate::runtime::ServerEnv;
use crate::runtime::config::ServerError;
use crate::runtime::listeners::remote::{build_quic_listener_for, build_ws_listener};
pub(crate) use crate::runtime::listeners::retry::Waits;
use crate::transport::quic::QuicListener;
use crate::transport::{Incoming, WsListener};
use phux_protocol::wire::{ListenerDisabledReason, RemoteListenerSlot, RemoteListenerTransport};
use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

mod addr_events;
mod discover;
pub(super) mod one;
pub(crate) mod one_attach;
pub(super) mod remote;
mod retry;
mod stand_in;
#[cfg(feature = "line2")]
pub(crate) mod two;

/// The server that whoever comes in on these listeners is for.
pub(crate) trait Home: Clone {
    /// Where its certificates, tokens and records are.
    fn env(&self) -> Arc<ServerEnv>;
    /// Whether only enrolled devices come in.
    fn workload_mtls_required(&self) -> bool;
    /// Keep the outcome of a bind for whoever asks what is open.
    fn record(&self, slot: RemoteListenerSlot);
    /// Add to a new QUIC listener what this server has.
    fn adopt(&self, listener: QuicListener) -> QuicListener;
    /// How long it waits for a port that is held.
    fn waits(&self) -> Waits;
    /// Fires when the server stops.
    fn stops(&self) -> &CancellationToken;
    /// Serve whoever comes in on it until the server stops.
    async fn accept<L: Incoming>(&self, listener: &L) -> Result<(), ServerError>;
}

/// A boxed accept loop, so heterogeneous listeners can share one
/// [`futures_util::future::select_all`] set.
pub(in crate::runtime) type AcceptLoopFuture<'a> =
    std::pin::Pin<Box<dyn Future<Output = Result<(), ServerError>> + 'a>>;

/// The explicitly configured additive listeners, alongside the addresses they
/// were asked for: the auto-bound overlay listener may claim only the ports
/// no explicit address took.
pub(in crate::runtime) struct ConfiguredListeners {
    pub(in crate::runtime) ws_addr: Option<SocketAddr>,
    pub(in crate::runtime) quic_addr: Option<SocketAddr>,
    pub(in crate::runtime) remote: RemoteListeners,
}

impl ConfiguredListeners {
    /// Bind the resolved opt-in addresses that were asked for.
    pub(in crate::runtime) async fn bind(
        ws_addr: Option<SocketAddr>,
        quic_addr: Option<SocketAddr>,
        home: &impl Home,
    ) -> Self {
        Self {
            ws_addr,
            quic_addr,
            remote: RemoteListeners::bind(ws_addr, quic_addr, home).await,
        }
    }

    /// The overlay ports no explicitly configured address claimed.
    pub(in crate::runtime) fn unclaimed_overlay_ports(&self) -> AutoOverlayPorts {
        let free = |asked: Option<SocketAddr>, port| asked.is_none().then_some(port);
        AutoOverlayPorts {
            ws: free(self.ws_addr, DEFAULT_WS_PORT),
            quic: free(self.quic_addr, DEFAULT_QUIC_PORT),
        }
    }

    /// The always-on UDS loop plus the additive remote ones.
    pub(in crate::runtime) fn accept_loops<'a>(
        &'a self,
        uds: &'a crate::transport::UdsListener,
        home: &'a impl Home,
    ) -> Vec<AcceptLoopFuture<'a>> {
        let mut accepts: Vec<AcceptLoopFuture<'a>> = vec![Box::pin(home.accept(uds))];
        accepts.extend(self.remote.accept_loops(home));
        accepts
    }
}

/// Bound WebSocket and QUIC listeners; each bind outcome is recorded for
/// `GET_STATE`. An address that fails to bind transiently (not assigned
/// yet, port briefly held) is retried inside its accept loop and goes live
/// there, with no restart.
pub(in crate::runtime) struct RemoteListeners {
    pub(in crate::runtime) ws: Option<WsListener>,
    pub(in crate::runtime) quic: Option<QuicListener>,
    waiting: Vec<(RemoteListenerTransport, SocketAddr, std::io::ErrorKind)>,
}

impl RemoteListeners {
    pub(in crate::runtime) async fn bind(
        ws_addr: Option<SocketAddr>,
        quic_addr: Option<SocketAddr>,
        home: &impl Home,
    ) -> Self {
        let mut waiting = Vec::new();
        let mut not_bindable_yet = |transport, addr| {
            let kind = transient_bind_error(transport, addr, home);
            if let Some(kind) = kind {
                waiting.push((transport, addr, kind));
            }
            kind.is_some()
        };
        let ws = match ws_addr {
            Some(addr) if !not_bindable_yet(RemoteListenerTransport::Wss, addr) => {
                bind_ws(addr, home).await
            }
            _ => None,
        };
        let quic = quic_addr
            .filter(|&addr| !not_bindable_yet(RemoteListenerTransport::Quic, addr))
            .and_then(|addr| bind_quic(addr, home));
        Self { ws, quic, waiting }
    }

    pub(in crate::runtime) fn accept_loops<'a>(
        &'a self,
        home: &'a impl Home,
    ) -> Vec<AcceptLoopFuture<'a>> {
        let mut accepts: Vec<AcceptLoopFuture<'a>> = Vec::new();
        if let Some(ws) = &self.ws {
            accepts.push(Box::pin(home.accept(ws)));
        }
        if let Some(quic) = &self.quic {
            accepts.push(Box::pin(home.accept(quic)));
        }
        for &(transport, addr, first) in &self.waiting {
            let is_held = first == std::io::ErrorKind::AddrInUse;
            let stands_in = is_held && home.waits().is_behind();
            let serves = serve_when_bindable(transport, addr, first, stands_in, home);
            accepts.push(Box::pin(serves));
        }
        accepts
    }
}

/// Build the WebSocket listener for `addr` and record its slot.
async fn bind_ws(addr: SocketAddr, home: &impl Home) -> Option<WsListener> {
    let (listener, slot) =
        build_ws_listener(addr, home.workload_mtls_required(), &home.env()).await;
    home.record(slot);
    listener
}

/// Build the QUIC listener for `addr` and record its slot.
fn bind_quic(addr: SocketAddr, home: &impl Home) -> Option<QuicListener> {
    let (listener, slot) =
        build_quic_listener_for(addr, home.workload_mtls_required(), &home.env());
    home.record(slot);
    listener.map(|listener| home.adopt(listener))
}

fn record_waiting(
    home: &impl Home,
    transport: RemoteListenerTransport,
    addr: SocketAddr,
    err: &std::io::Error,
) {
    let slot = RemoteListenerSlot::waiting(transport, addr.to_string(), err.to_string());
    home.record(slot);
}

/// Probe `addr`; when it fails for a reason that can clear by itself, log
/// and record the listener as waiting and return the error kind.
fn transient_bind_error(
    transport: RemoteListenerTransport,
    addr: SocketAddr,
    home: &impl Home,
) -> Option<std::io::ErrorKind> {
    let err = retry::probe_bind(transport, addr)
        .err()
        .filter(retry::is_transient)?;
    warn!(%transport, addr = %addr, error = %err, "remote listener address not bindable yet; retrying until it is");
    record_waiting(home, transport, addr, &err);
    Some(err.kind())
}

/// Retry a transiently failed bind for the life of the server, then serve
/// it like any other accept loop. Giving up (a permanent error, a port held
/// too long) records the listener disabled and parks on cancellation, so
/// [`drive_accept_loops`] never reads it as a loop ending.
async fn serve_when_bindable(
    transport: RemoteListenerTransport,
    addr: SocketAddr,
    first: std::io::ErrorKind,
    stands_in: bool,
    home: &impl Home,
) -> Result<(), ServerError> {
    let bindable = retry::retry_until_bindable(
        first,
        home.waits(),
        || retry::probe_bind(transport, addr),
        |err| {
            warn!(%transport, addr = %addr, error = %err, "remote listener still not bindable; retrying");
            record_waiting(home, transport, addr, err);
        },
        home.stops(),
    );
    let outcome = tokio::select! {
        outcome = bindable => outcome,
        never = stand_in::serve(transport, addr, home), if stands_in => match never {},
    };
    match outcome {
        retry::Retried::Cancelled => return Ok(()),
        retry::Retried::GaveUp(err) => {
            warn!(%transport, addr = %addr, error = %err, "remote listener bind gave up; UDS only");
            let slot = RemoteListenerSlot::disabled(
                transport,
                Some(addr.to_string()),
                ListenerDisabledReason::BindFailed,
            );
            home.record(slot);
        }
        retry::Retried::Bindable => {
            info!(%transport, addr = %addr, "remote listener address is bindable now; binding");
            if transport == RemoteListenerTransport::Wss {
                if let Some(ws) = bind_ws(addr, home).await {
                    return home.accept(&ws).await;
                }
            } else if let Some(quic) = bind_quic(addr, home) {
                return home.accept(&quic).await;
            }
        }
    }
    home.stops().cancelled().await;
    Ok(())
}

/// Run every accept loop concurrently. The first fatal result cancels the
/// rest, and every loop is still joined so its clients can flush
/// `SERVER_SHUTDOWN`.
pub(in crate::runtime) async fn drive_accept_loops(
    accepts: Vec<AcceptLoopFuture<'_>>,
    root_token: &CancellationToken,
) -> Result<(), ServerError> {
    let (mut result, _index, remaining) = futures_util::future::select_all(accepts).await;
    if result.is_err() {
        root_token.cancel();
    }
    for tail in futures_util::future::join_all(remaining).await {
        if result.is_ok() && tail.is_err() {
            result = tail;
        }
    }
    result
}

/// Default WebSocket port for the auto-configured overlay listener.
pub const DEFAULT_WS_PORT: u16 = 8787;

/// Default QUIC port for the auto-configured overlay listener.
pub const DEFAULT_QUIC_PORT: u16 = 8788;

/// Environment escape hatch disabling the overlay auto-listen entirely.
pub(super) const DISABLE_AUTO_LISTEN_ENV: &str = "PHUX_NO_AUTO_LISTEN";

/// Whether the auto-bound overlay listener (ADR-0081) may run. It is safe to
/// default on because it binds only a detected overlay address (never
/// `0.0.0.0`), is TLS-only, and its token store admits nobody until
/// `phux pair`. `PHUX_NO_AUTO_LISTEN` disables it, and only the default
/// profile binds: ports are host-global, so a dev profile would race the
/// installed server (ADR-0080).
pub(in crate::runtime) const fn auto_overlay_gate_open(
    disabled: bool,
    default_profile: bool,
) -> bool {
    !disabled && default_profile
}

/// Which auto-bound overlay ports no explicit address claimed.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AutoOverlayPorts {
    /// The WebSocket port ([`DEFAULT_WS_PORT`]), if unclaimed.
    pub(crate) ws: Option<u16>,
    /// The QUIC port ([`DEFAULT_QUIC_PORT`]), if unclaimed.
    pub(crate) quic: Option<u16>,
}

impl AutoOverlayPorts {
    /// With neither port free, detection has no consumer and must not run.
    pub(in crate::runtime) const fn any(self) -> bool {
        self.ws.is_some() || self.quic.is_some()
    }
}

/// Detect the overlay address and serve the auto-bound listeners (ADR-0081).
/// Detection shells out to `tailscale` on a blocking thread after the accept
/// loops are live, and keeps retrying until an address appears (#2430). With
/// nothing to bind it parks on cancellation, so `select_all` still reads a
/// first completion as "an accept loop ended".
pub(crate) async fn serve_auto_overlay_listeners(
    gate_open: bool,
    ports: AutoOverlayPorts,
    detect: fn() -> Vec<std::net::IpAddr>,
    home: &impl Home,
) -> Result<(), ServerError> {
    if !gate_open {
        home.stops().cancelled().await;
        return Ok(());
    }
    let record_waiting_for_address = || {
        info!("no overlay address yet; the overlay listeners start once one appears");
        for (free, transport) in [
            (ports.ws, RemoteListenerTransport::Wss),
            (ports.quic, RemoteListenerTransport::Quic),
        ] {
            if free.is_some() {
                let slot = RemoteListenerSlot::waiting_for_address(transport);
                home.record(slot);
            }
        }
    };
    let Some(ip) =
        discover::detect_until_found(detect, record_waiting_for_address, home.stops()).await
    else {
        return Ok(());
    };

    let remote = RemoteListeners::bind(
        ports.ws.map(|port| SocketAddr::new(ip, port)),
        ports.quic.map(|port| SocketAddr::new(ip, port)),
        home,
    )
    .await;
    let accepts = remote.accept_loops(home);
    if accepts.is_empty() {
        debug!("no auto-bound overlay listener; nothing to bind");
        home.stops().cancelled().await;
        return Ok(());
    }

    drive_accept_loops(accepts, home.stops()).await
}
