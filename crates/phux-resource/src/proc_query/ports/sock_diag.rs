//! Linux `NETLINK_SOCK_DIAG`: the kernel lists only the TCP sockets in
//! `LISTEN` state, so the cost follows the host's listeners, not every
//! connection it holds (as reading `/proc/net/tcp` would). The message
//! layouts are `linux/netlink.h` and `linux/inet_diag.h`; the codec is
//! compiled everywhere so it is tested everywhere.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use phux_core::process::PortFamily;

use super::proc_net::ListenRow;

/// `struct nlmsghdr`: length, type, flags, sequence, port id.
const HEADER: usize = 16;
/// `struct inet_diag_req_v2`: family, protocol, ext, pad, states, sockid.
const REQUEST: usize = 56;
/// `struct inet_diag_msg`, through `idiag_inode`.
const DIAG_MSG: usize = 72;
/// `SOCK_DIAG_BY_FAMILY`.
const SOCK_DIAG_BY_FAMILY: u16 = 20;
/// `NLM_F_REQUEST | NLM_F_DUMP`.
const DUMP_REQUEST: u16 = 0x1 | 0x300;
/// `NLMSG_ERROR`.
const NLMSG_ERROR: u16 = 2;
/// `NLMSG_DONE`.
const NLMSG_DONE: u16 = 3;
/// `TCP_LISTEN` in `include/net/tcp_states.h`.
const TCP_LISTEN: u8 = 10;
/// `IPPROTO_TCP`.
const IPPROTO_TCP: u8 = 6;

/// The `AF_*` number of `family`.
const fn af(family: PortFamily) -> u8 {
    match family {
        PortFamily::Ipv4 => 2,
        PortFamily::Ipv6 => 10,
    }
}

/// One dump request: every TCP socket of `family` in `LISTEN`.
pub(super) fn request(family: PortFamily) -> [u8; HEADER + REQUEST] {
    let mut message = [0_u8; HEADER + REQUEST];
    let length = u32::try_from(HEADER + REQUEST).unwrap_or(u32::MAX);
    message[0..4].copy_from_slice(&length.to_ne_bytes());
    message[4..6].copy_from_slice(&SOCK_DIAG_BY_FAMILY.to_ne_bytes());
    message[6..8].copy_from_slice(&DUMP_REQUEST.to_ne_bytes());
    message[HEADER] = af(family);
    message[HEADER + 1] = IPPROTO_TCP;
    message[HEADER + 4..HEADER + 8].copy_from_slice(&(1_u32 << TCP_LISTEN).to_ne_bytes());
    message
}

/// Where one received datagram leaves the dump.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Batch {
    /// More datagrams follow.
    More,
    /// `NLMSG_DONE`: the dump is complete.
    Done,
}

/// Fold one received datagram into `rows`; `None` on an `NLMSG_ERROR` or a
/// malformed message, which spoils the whole dump.
pub(super) fn read_batch(
    mut datagram: &[u8],
    family: PortFamily,
    rows: &mut Vec<ListenRow>,
) -> Option<Batch> {
    while !datagram.is_empty() {
        let (kind, payload, rest) = message(datagram)?;
        match kind {
            NLMSG_DONE => return Some(Batch::Done),
            NLMSG_ERROR => return None,
            _ => rows.extend(listen_row(payload, family)),
        }
        datagram = rest;
    }
    Some(Batch::More)
}

/// The first message of `datagram`: its type, payload, and what follows it
/// (messages are 4-byte aligned).
fn message(datagram: &[u8]) -> Option<(u16, &[u8], &[u8])> {
    let length = usize::try_from(u32::from_ne_bytes(datagram.get(0..4)?.try_into().ok()?)).ok()?;
    let kind = u16::from_ne_bytes(datagram.get(4..6)?.try_into().ok()?);
    let payload = datagram.get(HEADER..length)?;
    let rest = datagram
        .get(length.next_multiple_of(4)..)
        .unwrap_or_default();
    Some((kind, payload, rest))
}

/// One `inet_diag_msg`: state, then `id.idiag_sport` (network order) and
/// `id.idiag_src` (network-order bytes), then `idiag_inode`.
fn listen_row(payload: &[u8], family: PortFamily) -> Option<ListenRow> {
    let payload = payload.get(..DIAG_MSG)?;
    if payload[0] != af(family) || payload[1] != TCP_LISTEN {
        return None;
    }
    let port = u16::from_be_bytes(payload[4..6].try_into().ok()?);
    let source: [u8; 16] = payload[8..24].try_into().ok()?;
    let address = match family {
        PortFamily::Ipv4 => IpAddr::V4(Ipv4Addr::new(source[0], source[1], source[2], source[3])),
        PortFamily::Ipv6 => IpAddr::V6(Ipv6Addr::from(source)),
    };
    let inode = u32::from_ne_bytes(payload[68..72].try_into().ok()?);
    Some(ListenRow {
        inode: u64::from(inode),
        family,
        address,
        port,
    })
}

/// Every listening TCP socket in this process's network namespace, both
/// families; `None` when the kernel refuses the dump (no `sock_diag`, a
/// seccomp filter), so the caller can fall back to `/proc/net/tcp`.
#[cfg(target_os = "linux")]
pub(super) fn listeners() -> Option<Vec<ListenRow>> {
    use nix::sys::socket::{AddressFamily, NetlinkAddr, SockFlag, SockProtocol, SockType, socket};
    let socket = socket(
        AddressFamily::Netlink,
        SockType::Datagram,
        SockFlag::SOCK_CLOEXEC,
        SockProtocol::NetlinkSockDiag,
    )
    .ok()?;
    nix::sys::socket::connect(
        std::os::fd::AsRawFd::as_raw_fd(&socket),
        &NetlinkAddr::new(0, 0),
    )
    .ok()?;
    let mut rows = Vec::new();
    for family in [PortFamily::Ipv4, PortFamily::Ipv6] {
        dump(&socket, family, &mut rows)?;
    }
    Some(rows)
}

/// One family's dump on `socket`, read to `NLMSG_DONE`.
#[cfg(target_os = "linux")]
fn dump(
    socket: &std::os::fd::OwnedFd,
    family: PortFamily,
    rows: &mut Vec<ListenRow>,
) -> Option<()> {
    use nix::sys::socket::{MsgFlags, recv, send};
    use std::os::fd::AsRawFd as _;
    let fd = socket.as_raw_fd();
    send(fd, &request(family), MsgFlags::empty()).ok()?;
    // The kernel fills a datagram up to a page or so; this holds several.
    let mut buffer = vec![0_u8; 32 * 1024];
    loop {
        let received = recv(fd, &mut buffer, MsgFlags::empty())
            .ok()
            .filter(|bytes| *bytes > 0)?;
        if read_batch(buffer.get(..received)?, family, rows)? == Batch::Done {
            return Some(());
        }
    }
}
