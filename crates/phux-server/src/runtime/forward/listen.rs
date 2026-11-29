//! `FORWARD_LISTEN`: a listener on the server's own loopback whose every
//! accepted connection becomes a forward of the listening connection
//! (reverse forwarding, like `ssh -R`; `docs/ssh.md#forwarding-a-port`).
//!
//! The sockets are bound on the dispatcher, so the answer carries the port;
//! one accept task per socket then runs until the listener is stopped or its
//! connection ends. An accepted connection takes one of the connection's
//! forward slots and is announced with `forward_accepted`; the client pumps
//! it with `FORWARD_READ` and `FORWARD_WRITE` like any forward, so the
//! reaper and the limits apply unchanged. With every slot taken it is
//! closed at once.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use phux_protocol::forward::{ForwardDirection, ForwardSpec};
use phux_protocol::wire::frame::{AgentEvent, CommandResult, CommandValue, ErrorCode, FrameKind};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;
use tracing::warn;

use super::Forwards;
use super::registry::{self, Serving};
use super::slots::Traffic;
use crate::runtime::commands::CommandContext;
use crate::state::{ClientId, Outbound, SharedState};

/// After a failed accept (out of descriptors, say), wait this long before
/// the next, so the task does not spin.
const ACCEPT_BACKOFF: Duration = Duration::from_millis(100);

/// The loopback addresses `listen_host` names: `localhost` is both
/// families, the IPv6 one only where this host has it.
fn loopback(listen_host: &str) -> Result<&'static [IpFamily], CommandResult> {
    match listen_host {
        "localhost" => Ok(&[IpFamily::V4, IpFamily::V6Optional]),
        "127.0.0.1" => Ok(&[IpFamily::V4]),
        "::1" => Ok(&[IpFamily::V6]),
        other => Err(CommandResult::error(
            ErrorCode::PermissionDenied,
            format!(
                "a server listener binds only loopback (`localhost`, `127.0.0.1`, or `::1`), \
                 not {other:?}"
            ),
        )),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IpFamily {
    V4,
    V6,
    /// `::1` when this host has IPv6 and the port is free there too.
    V6Optional,
}

impl IpFamily {
    const fn addr(self, port: u16) -> SocketAddr {
        match self {
            Self::V4 => SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), port),
            Self::V6 | Self::V6Optional => {
                SocketAddr::new(std::net::IpAddr::V6(Ipv6Addr::LOCALHOST), port)
            }
        }
    }
}

/// The sockets of one listener and the port they share.
#[derive(Debug)]
struct Bound {
    sockets: Vec<TcpListener>,
    port: u16,
    /// `localhost` only when both families were bound.
    listen_host: &'static str,
}

/// Bind `families` on `port`, the first deciding the port when it is 0.
fn bind(families: &[IpFamily], port: u16) -> std::io::Result<Bound> {
    let mut sockets = Vec::new();
    let mut port = port;
    for family in families {
        match bind_one(family.addr(port)) {
            Ok(socket) => {
                port = socket.local_addr()?.port();
                sockets.push(socket);
            }
            Err(err) if *family == IpFamily::V6Optional => {
                tracing::debug!(%err, port, "forward listener stays on IPv4 only");
            }
            Err(err) => return Err(err),
        }
    }
    let listen_host = match sockets.as_slice() {
        [_, _] => "localhost",
        _ if families.first() == Some(&IpFamily::V6) => "::1",
        _ => "127.0.0.1",
    };
    Ok(Bound {
        sockets,
        port,
        listen_host,
    })
}

fn bind_one(addr: SocketAddr) -> std::io::Result<TcpListener> {
    let socket = std::net::TcpListener::bind(addr)?;
    socket.set_nonblocking(true)?;
    TcpListener::from_std(socket)
}

/// Check `spec` before anything is bound.
fn validate(spec: &ForwardSpec) -> Result<&'static [IpFamily], CommandResult> {
    if spec.host.is_empty() || spec.port == 0 {
        return Err(CommandResult::error(
            ErrorCode::InvalidCommand,
            "a server listener names the target its client dials, host and port",
        ));
    }
    loopback(&spec.listen_host)
}

/// `FORWARD_LISTEN`: bind, register, and start accepting; answered with the
/// listener as registered.
pub(super) fn listen(
    ctx: &CommandContext,
    forwards: &Forwards,
    spec: ForwardSpec,
) -> CommandResult {
    match start(ctx, forwards, spec) {
        Ok(listener) => listener,
        Err(refused) => refused,
    }
}

fn start(
    ctx: &CommandContext,
    forwards: &Forwards,
    mut spec: ForwardSpec,
) -> Result<CommandResult, CommandResult> {
    let families = validate(&spec)?;
    // Refused before binding: a full registry should not take a port first.
    ctx.state
        .with(|s| s.forward_registry().admit(ctx.client_id))?;
    let bound = bind(families, spec.listen_port).map_err(|err| {
        CommandResult::error(
            ErrorCode::Unavailable,
            format!(
                "cannot listen on {}: {err}",
                super::literal(&spec.listen_host, spec.listen_port)
            ),
        )
    })?;
    bound.listen_host.clone_into(&mut spec.listen_host);
    spec.listen_port = bound.port;
    let stop = ctx.token.child_token();
    let traffic = Arc::new(Traffic::default());
    let serving = Serving {
        stop: stop.clone(),
        traffic: Arc::clone(&traffic),
    };
    let listener = registry::register(
        ctx,
        "FORWARD_LISTEN",
        ForwardDirection::Remote,
        spec,
        Some(serving),
    )?;
    let accepting = Accepting {
        state: ctx.state.clone(),
        client: ctx.client_id,
        out_tx: ctx.out_tx.clone(),
        token: ctx.token.clone(),
        forwards: forwards.clone(),
        listener: listener.id,
        label: super::literal(&listener.spec.listen_host, listener.spec.listen_port),
        traffic,
    };
    for socket in bound.sockets {
        tokio::task::spawn_local(accepting.clone().run(socket, stop.clone()));
    }
    Ok(CommandResult::OkWith(CommandValue::ForwardListener(
        Box::new(listener),
    )))
}

/// One listener's accept side, shared by its sockets' tasks.
#[derive(Clone)]
struct Accepting {
    state: SharedState,
    client: ClientId,
    out_tx: tokio::sync::mpsc::Sender<Outbound>,
    /// The connection's cancellation, which ends its reaper.
    token: CancellationToken,
    forwards: Forwards,
    listener: u64,
    /// `listen_host:port`, as the audit log names the listener.
    label: String,
    traffic: Arc<Traffic>,
}

impl Accepting {
    /// Accept on `socket` until `stop`; dropping `socket` then closes it.
    async fn run(self, socket: TcpListener, stop: CancellationToken) {
        loop {
            let accepted = tokio::select! {
                biased;
                () = stop.cancelled() => return,
                accepted = socket.accept() => accepted,
            };
            match accepted {
                Ok((stream, peer)) => self.accept(stream, peer).await,
                Err(err) => {
                    warn!(listener = self.listener, %err, "forward listener accept failed");
                    tokio::time::sleep(ACCEPT_BACKOFF).await;
                }
            }
        }
    }

    /// Make `stream` a forward and tell the client, or close it when the
    /// connection holds all the forwards it may.
    async fn accept(&self, stream: TcpStream, peer: SocketAddr) {
        let Ok(reservation) = self.forwards.reserve(self.label.clone()) else {
            // Dropping `stream` closes it: the peer reads the end.
            self.audit_open(None, peer, crate::audit::Outcome::Denied);
            return;
        };
        let forward = reservation.id();
        // Small interactive writes should not wait on Nagle behind the phux hop.
        let _ = stream.set_nodelay(true);
        if !reservation.fulfill_accepted(stream, Arc::clone(&self.traffic)) {
            return;
        }
        super::ensure_reaper(&self.state, self.client, &self.token, &self.forwards);
        self.audit_open(Some(forward), peer, crate::audit::Outcome::Allowed);
        let accepted = FrameKind::Event {
            terminal: None,
            event: AgentEvent::ForwardAccepted {
                listener: self.listener,
                forward,
            },
            stamp: None,
        };
        if self.out_tx.send(Outbound::Frame(accepted)).await.is_err()
            && let Some(closed) = self.forwards.close(forward)
        {
            super::audit_close(&self.state, self.client, &closed, "disconnected");
        }
    }

    /// `forward.open` for an accepted connection: the listener as target,
    /// the peer's port in the detail. `forward` is `None` when refused.
    fn audit_open(&self, forward: Option<u64>, peer: SocketAddr, outcome: crate::audit::Outcome) {
        if !crate::audit::enabled() {
            return;
        }
        let actor = self.state.with(|s| s.audit_actor(self.client));
        let reason = forward.is_none().then_some("full");
        crate::audit::emit(
            crate::audit::Kind::ForwardOpen,
            actor,
            "FORWARD_LISTEN",
            Some(self.label.clone()),
            outcome,
            serde_json::json!({
                "client": self.client.0,
                "listener": self.listener,
                "forward": forward,
                "peer_port": peer.port(),
                "reason": reason,
            }),
        );
    }
}

#[cfg(test)]
#[path = "listen_tests.rs"]
mod tests;
