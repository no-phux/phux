//! Where a loopback forward listens here: the remote's own number unless a
//! program on this machine serves it, stepping over the `TIME_WAIT` a
//! stopped forward leaves, with each platform's `SO_REUSEADDR` rules.

use std::io;
#[cfg(not(any(target_os = "linux", target_os = "android")))]
use std::net::TcpStream as StdTcpStream;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
#[cfg(not(any(target_os = "linux", target_os = "android")))]
use std::time::Duration;

use tokio::net::{TcpListener, TcpSocket};

use super::{EnsureError, Port};

/// Listen on this machine's loopback for a forward of `port`.
///
/// On `port` itself when it is free and this program may, else ([`Port::Prefer`]) on
/// a port the system picks. `[::1]` joins `127.0.0.1` when the machine has it, so
/// `localhost` reaches the forward first whichever family a browser tries.
///
/// # Errors
/// The port is taken and [`Port::Same`] was wanted, or nothing can listen.
pub fn bind_loopback(port: u16, wanted: Port) -> Result<Vec<TcpListener>, EnsureError> {
    let listen = |err: io::Error| EnsureError::Listen(err.to_string());
    match bind_same(port) {
        Ok(same) => return Ok(same),
        Err(err) => match (err.kind(), wanted) {
            // Only the system may listen below 1024.
            (io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied, Port::Prefer) => {}
            (io::ErrorKind::AddrInUse, Port::Same) => return Err(EnsureError::PortTaken(port)),
            _ => return Err(listen(err)),
        },
    }
    bind_elsewhere().map_err(listen)
}

/// Both loopbacks at a port the system picks; `[::1]` is best effort, as a
/// link that names it needs it and `localhost` does not.
fn bind_elsewhere() -> io::Result<Vec<TcpListener>> {
    let v4 = listen_on(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), Reuse::No)?;
    let picked = v4.local_addr()?.port();
    let mut listeners = vec![v4];
    if let Ok(v6) = listen_on(SocketAddr::from((Ipv6Addr::LOCALHOST, picked)), Reuse::No) {
        listeners.push(v6);
    }
    Ok(listeners)
}

/// Both loopbacks at `port`, unless a program here serves it
/// (`AddrInUse`), stepping over the `TIME_WAIT` connections a stopped
/// forward leaves so stopping one and clicking again keeps its number.
///
/// Linux never lets `SO_REUSEADDR` share a port with a listener, a wildcard
/// one included, and steps over `TIME_WAIT` only when the socket that left
/// it had the option too: every bind here sets it.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn bind_same(port: u16) -> io::Result<Vec<TcpListener>> {
    bind_both(port, Reuse::TimeWait)
}

/// Both loopbacks at `port`, unless a program here serves it
/// (`AddrInUse`), stepping over the `TIME_WAIT` connections a stopped
/// forward leaves so stopping one and clicking again keeps its number.
///
/// On macOS and the BSDs `SO_REUSEADDR` also stacks a loopback listener over
/// a program's wildcard one, so it is never the first try: an exclusive bind
/// refuses every listener, and also `TIME_WAIT`. Only when that fails does a
/// connect tell the two apart, so a program's own port is touched only when
/// it is already known to be held; with nothing answering, the bind is made
/// again over the `TIME_WAIT` alone.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn bind_same(port: u16) -> io::Result<Vec<TcpListener>> {
    match bind_both(port, Reuse::No) {
        Err(err) if err.kind() == io::ErrorKind::AddrInUse => {}
        bound => return bound,
    }
    if served_here(port) {
        return Err(io::ErrorKind::AddrInUse.into());
    }
    bind_both(port, Reuse::TimeWait)
}

/// Whether a program here answers on `port` at either loopback address.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn served_here(port: u16) -> bool {
    let policy = phux_dial::network::MachinePolicy::read();
    let answers = |addr: SocketAddr| {
        // A forbidden probe cannot establish that the port is free.
        if policy.address(false, Some(addr.ip())).is_err() {
            return true;
        }
        // Loopback refuses at once; the deadline only bounds a stall.
        StdTcpStream::connect_timeout(&addr, Duration::from_millis(250)).is_ok()
    };
    answers(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
        || answers(SocketAddr::from((Ipv6Addr::LOCALHOST, port)))
}

pub(super) fn bind_both(port: u16, reuse: Reuse) -> io::Result<Vec<TcpListener>> {
    let v4 = listen_on(SocketAddr::from((Ipv4Addr::LOCALHOST, port)), reuse)?;
    match listen_on(SocketAddr::from((Ipv6Addr::LOCALHOST, port)), reuse) {
        Ok(v6) => Ok(vec![v4, v6]),
        // No IPv6 loopback here: nothing can hold the port on it either.
        Err(err) if err.kind() == io::ErrorKind::AddrNotAvailable => Ok(vec![v4]),
        Err(err) => Err(err),
    }
}

/// Whether a bind may share its port with what lingers there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reuse {
    /// Fail while anything holds the port.
    No,
    /// `SO_REUSEADDR`: step over `TIME_WAIT` connections.
    TimeWait,
}

fn listen_on(addr: SocketAddr, reuse: Reuse) -> io::Result<TcpListener> {
    let socket = if addr.is_ipv4() {
        TcpSocket::new_v4()?
    } else {
        TcpSocket::new_v6()?
    };
    socket.set_reuseaddr(reuse == Reuse::TimeWait)?;
    socket.bind(addr)?;
    socket.listen(1024)
}
