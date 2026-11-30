//! The text of `/proc/net/tcp` and `tcp6`. Compiled everywhere so the
//! parser is tested everywhere.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use phux_core::process::PortFamily;

/// `st` of a socket in `TCP_LISTEN`.
const LISTEN_STATE: &str = "0A";

/// One listening socket: its inode and where it is bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ListenRow {
    pub(super) inode: u64,
    pub(super) family: PortFamily,
    pub(super) address: IpAddr,
    pub(super) port: u16,
}

/// Every `LISTEN` row of one table; the header and malformed rows are
/// skipped.
pub(super) fn listen_rows(table: &str, family: PortFamily) -> Vec<ListenRow> {
    table
        .lines()
        .filter_map(|line| listen_row(line, family))
        .collect()
}

/// `sl local rem st tx:rx tr:when retrnsmt uid timeout inode ...`.
fn listen_row(line: &str, family: PortFamily) -> Option<ListenRow> {
    let mut fields = line.split_whitespace().skip(1);
    let local = fields.next()?;
    if fields.nth(1)? != LISTEN_STATE {
        return None;
    }
    let inode = fields.nth(5)?.parse().ok().filter(|inode| *inode != 0)?;
    let (address, port) = endpoint(local, family)?;
    Some(ListenRow {
        inode,
        family,
        address,
        port,
    })
}

/// `ADDR:PORT` in hex. The address is the kernel's in-memory
/// (network-order) bytes printed as native 32-bit words, so each word's
/// native bytes are the address bytes; the port is a plain number.
fn endpoint(text: &str, family: PortFamily) -> Option<(IpAddr, u16)> {
    let (address, port) = text.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let address = match family {
        PortFamily::Ipv4 => IpAddr::V4(Ipv4Addr::from(address_bytes::<4>(address)?)),
        PortFamily::Ipv6 => IpAddr::V6(Ipv6Addr::from(address_bytes::<16>(address)?)),
    };
    Some((address, port))
}

/// `N` address bytes from `N * 2` hex digits of native-order words.
fn address_bytes<const N: usize>(hex: &str) -> Option<[u8; N]> {
    if hex.len() != N * 2 {
        return None;
    }
    let mut bytes = [0_u8; N];
    for (index, word) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let digits = hex.get(index * 8..index * 8 + 8)?;
        *word = u32::from_str_radix(digits, 16).ok()?.to_ne_bytes();
    }
    Some(bytes)
}

/// The inode a `/proc/<pid>/fd/N` link names, when it is a socket.
pub(super) fn socket_inode(link: &str) -> Option<u64> {
    link.strip_prefix("socket:[")?
        .strip_suffix(']')?
        .parse()
        .ok()
}
