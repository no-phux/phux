//! macOS: each process's descriptors (`proc_pidinfo(PROC_PIDLISTFDS)`), then
//! every socket's TCP state (`proc_pidfdinfo(PROC_PIDFDSOCKETINFO)`).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use phux_core::process::{ListeningPort, PortFamily};

use super::darwin::{SOCKINFO_TCP, SocketFdInfo, TSI_S_LISTEN};

/// The listening sockets `tree` holds; `None` when its root's
/// descriptors cannot be listed (it is gone, or runs as another user).
pub(super) fn listening_sockets(_root: i32, tree: &[i32]) -> Option<Vec<ListeningPort>> {
    let (root, descendants) = tree.split_first()?;
    let mut ports = listening_in(*root)?;
    for &pid in descendants {
        ports.extend(listening_in(pid).unwrap_or_default());
    }
    Some(ports)
}

/// The listening TCP sockets among `pid`'s descriptors.
fn listening_in(pid: i32) -> Option<Vec<ListeningPort>> {
    let fds = socket_fds(pid)?;
    Some(
        fds.into_iter()
            .filter_map(|fd| listening_socket(pid, fd))
            .collect(),
    )
}

/// `pid`'s socket descriptors, from a list sized by a first call that
/// only counts.
fn socket_fds(pid: i32) -> Option<Vec<i32>> {
    let entry = size_of::<libc::proc_fdinfo>();
    // SAFETY: a null buffer of size 0 only asks for the byte count.
    let needed =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
    let needed = usize::try_from(needed).ok().filter(|bytes| *bytes > 0)?;
    // Room for descriptors opened between the two calls.
    let capacity = needed / entry + 16;
    let mut fds = vec![
        libc::proc_fdinfo {
            proc_fd: 0,
            proc_fdtype: 0,
        };
        capacity
    ];
    let bytes = i32::try_from(capacity * entry).ok()?;
    // SAFETY: `fds` is a live buffer of exactly `bytes` bytes of
    // `proc_fdinfo`, the type `PROC_PIDLISTFDS` writes.
    let filled = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDLISTFDS,
            0,
            fds.as_mut_ptr().cast(),
            bytes,
        )
    };
    let filled = usize::try_from(filled).ok().filter(|bytes| *bytes > 0)?;
    fds.truncate((filled / entry).min(capacity));
    let socket = u32::try_from(libc::PROX_FDTYPE_SOCKET).ok()?;
    Some(
        fds.into_iter()
            .filter(|fd| fd.proc_fdtype == socket)
            .map(|fd| fd.proc_fd)
            .collect(),
    )
}

/// The port `pid`'s descriptor `fd` listens on, if it is a TCP socket in
/// `LISTEN`.
fn listening_socket(pid: i32, fd: i32) -> Option<ListeningPort> {
    let info = SocketFdInfo::read(pid, fd)?;
    let socket = &info.psi;
    if socket.soi_kind != SOCKINFO_TCP {
        return None;
    }
    // SAFETY: `soi_kind` is `SOCKINFO_TCP`, so the kernel wrote the
    // union's `pri_tcp` arm; every bit pattern is a valid value of it.
    let tcp = unsafe { socket.soi_proto.pri_tcp };
    if tcp.tcpsi_state != TSI_S_LISTEN {
        return None;
    }
    let (address, family) = local_address(socket.soi_family, &tcp.tcpsi_ini.insi_laddr)?;
    // `insi_lport` holds a network-order `u16`.
    let port = u16::from_be(u16::try_from(tcp.tcpsi_ini.insi_lport).ok()?);
    Some(ListeningPort {
        port,
        address,
        family,
        pid,
    })
}

/// The bound address, by the socket's own family: an `AF_INET` socket's
/// address is the last four bytes of the `in4in6_addr`.
fn local_address(family: i32, bytes: &[u8; 16]) -> Option<(IpAddr, PortFamily)> {
    match family {
        libc::AF_INET => {
            let v4: [u8; 4] = bytes[12..].try_into().ok()?;
            Some((IpAddr::V4(Ipv4Addr::from(v4)), PortFamily::Ipv4))
        }
        libc::AF_INET6 => Some((IpAddr::V6(Ipv6Addr::from(*bytes)), PortFamily::Ipv6)),
        _ => None,
    }
}
