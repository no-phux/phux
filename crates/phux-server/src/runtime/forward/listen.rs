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
//! closed at once. A stop while the client's mailbox is full closes the
//! connection waiting to be announced, so the port is free at once.
//!
//! Binds never share a port with another program's listener. Linux never
//! lets `SO_REUSEADDR` do that and uses it only to step over `TIME_WAIT`, so
//! every bind there sets it. On macOS and the BSDs it would stack a loopback
//! listener over a program's wildcard one and take its loopback traffic, so
//! a bind there is exclusive first, and only when nothing answers on the
//! address is it made again over the `TIME_WAIT` alone: the policy of the
//! client's own loopback forwards (`phux-client-runtime`'s
//! `local_forward/bind.rs`).

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

use phux_protocol::forward::ForwardSpec;
use phux_protocol::wire::frame::{CommandResult, ErrorCode};
use tokio::net::{TcpListener, TcpSocket};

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
                 not {}",
                phux_protocol::text::quoted(other)
            ),
        )),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IpFamily {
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
pub(crate) struct Bound {
    pub(crate) sockets: Vec<TcpListener>,
    pub(crate) port: u16,
    /// `localhost` only when both families were bound.
    pub(crate) listen_host: &'static str,
}

/// Bind `families` on `port`, the first deciding the port when it is 0.
pub(crate) async fn bind(families: &[IpFamily], port: u16) -> std::io::Result<Bound> {
    phux_config::machine_policy::MachinePolicy::read().transport("forward", None)?;
    let mut sockets = Vec::new();
    let mut port = port;
    for family in families {
        match bind_one(family.addr(port)).await {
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

/// How long the macOS probe of a held port may take.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
const PROBE_DEADLINE: Duration = Duration::from_millis(250);

/// Pending connections a listener's backlog holds.
const BACKLOG: u32 = 1024;

/// Bind `addr` without sharing it with another listener (see the module
/// docs).
#[cfg(any(target_os = "linux", target_os = "android"))]
#[allow(clippy::unused_async, reason = "macOS probes the port, which awaits")]
async fn bind_one(addr: SocketAddr) -> std::io::Result<TcpListener> {
    listen_on(addr, true)
}

/// Bind `addr` without sharing it with another listener (see the module
/// docs). A port held only by `TIME_WAIT` refuses the exclusive bind too;
/// a connect tells the two apart, and touches a program's port only once
/// the bind already showed something holds it.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
async fn bind_one(addr: SocketAddr) -> std::io::Result<TcpListener> {
    match listen_on(addr, false) {
        Err(err) if err.kind() == std::io::ErrorKind::AddrInUse => {}
        bound => return bound,
    }
    // Loopback refuses at once; the deadline only bounds a stall. Awaited,
    // so the connection's other commands go on meanwhile.
    phux_config::machine_policy::MachinePolicy::read().address(false, Some(addr.ip()))?;
    let probe = TcpStream::connect(addr);
    let served = matches!(tokio::time::timeout(PROBE_DEADLINE, probe).await, Ok(Ok(_)));
    if served {
        return Err(std::io::ErrorKind::AddrInUse.into());
    }
    listen_on(addr, true)
}

fn listen_on(addr: SocketAddr, reuse_time_wait: bool) -> std::io::Result<TcpListener> {
    let socket = if addr.is_ipv4() {
        TcpSocket::new_v4()?
    } else {
        TcpSocket::new_v6()?
    };
    socket.set_reuseaddr(reuse_time_wait)?;
    socket.bind(addr)?;
    socket.listen(BACKLOG)
}

/// Check `spec` before anything is bound.
pub(crate) fn validate(spec: &ForwardSpec) -> Result<&'static [IpFamily], CommandResult> {
    if !spec.names_a_target() {
        return Err(CommandResult::error(
            ErrorCode::InvalidCommand,
            "a server listener names the target its client dials: a host and port, or a Unix \
             socket path",
        ));
    }
    loopback(&spec.listen_host)
}

#[cfg(test)]
#[path = "listen_tests.rs"]
mod tests;
