//! A server of phux 1.x beside a 2.0 one.

use std::path::Path;

use phux_config::socket::LINE_ONE_SOCKET;
use rustix::io::Errno;
use rustix::net::{self, AddressFamily, SocketAddrUnix, SocketType};

use super::First;

/// What is there of one beside the server on `socket`. One that is stopped
/// takes its socket away, and one that breaks down leaves it.
#[must_use]
pub fn looked_for(socket: &Path) -> First {
    if one_is_beside(socket) {
        First::Runs
    } else if socket.with_file_name(LINE_ONE_SOCKET).exists() {
        First::Broke
    } else {
        First::Gone
    }
}

/// Whether one runs beside the server on `socket`. This waits for nothing, also
/// where the old one is frozen and has more callers than it can hold.
#[must_use]
pub fn one_is_beside(socket: &Path) -> bool {
    let calls = || {
        let at = SocketAddrUnix::new(socket.with_file_name(LINE_ONE_SOCKET))?;
        let caller = net::socket(AddressFamily::UNIX, SocketType::STREAM, None)?;
        rustix::io::ioctl_fionbio(&caller, true)?;
        net::connect(&caller, &at)
    };
    matches!(calls(), Ok(()) | Err(Errno::AGAIN | Errno::INPROGRESS))
}
