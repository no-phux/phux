//! The TCP ports a process tree listens on: sockets in `LISTEN` state that
//! `root` or any descendant holds, read straight from the kernel.
//!
//! Linux parses the root's network namespace tables (`/proc/<root>/net/tcp`
//! and `tcp6`, state `0A`) and matches their socket inodes against each
//! process's `/proc/<pid>/fd/*` `socket:[inode]` links. macOS lists each
//! process's descriptors (`proc_pidinfo(PROC_PIDLISTFDS)`) and reads every
//! socket's TCP state (`proc_pidfdinfo(PROC_PIDFDSOCKETINFO)`). Elsewhere
//! there is no answer. Nothing is spawned and no tool output is parsed.

use phux_core::process::PortsRecord;

/// The TCP ports `root`'s process tree listens on, sorted and merged
/// ([`PortsRecord::normalized`]).
///
/// `None` is "no answer": an impossible or vanished `root`, or a platform
/// other than Linux and macOS. A descendant that cannot be inspected (it
/// exited mid-walk, or belongs to another user) is skipped.
#[must_use]
pub fn listening_ports(root: i32) -> Option<PortsRecord> {
    if root <= 0 {
        return None;
    }
    let tree = super::tree::process_tree(root);
    platform::listening_sockets(root, &tree).map(PortsRecord::normalized)
}

/// The text of `/proc/net/tcp` and `tcp6`. Compiled everywhere so the
/// parser is tested everywhere.
#[cfg_attr(
    not(target_os = "linux"),
    allow(
        dead_code,
        reason = "compiled everywhere so the parser is covered off a Linux CI leg"
    )
)]
mod proc_net {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    use phux_core::process::PortFamily;

    /// `st` of a socket in `TCP_LISTEN`.
    const LISTEN_STATE: &str = "0A";

    /// One listening row: the socket's inode and where it is bound.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) struct ListenRow {
        pub(super) inode: u64,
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
}

#[cfg(target_os = "linux")]
mod platform {
    use std::collections::HashMap;

    use phux_core::process::{ListeningPort, PortFamily};

    use super::proc_net::{ListenRow, listen_rows, socket_inode};

    /// The tables to read, each with its sockets' family.
    const TABLES: [(&str, PortFamily); 2] = [("tcp", PortFamily::Ipv4), ("tcp6", PortFamily::Ipv6)];

    /// The listening sockets of the root's namespace that `tree` holds.
    /// With nothing listening anywhere, no descriptor is read at all.
    pub(super) fn listening_sockets(root: i32, tree: &[i32]) -> Option<Vec<ListeningPort>> {
        let rows = namespace_listeners(root)?;
        if rows.is_empty() {
            return Some(Vec::new());
        }
        let owners = socket_owners(tree);
        Some(
            rows.into_iter()
                .filter_map(|(family, row)| owned_port(family, row, &owners))
                .collect(),
        )
    }

    /// Every `LISTEN` row in `root`'s network namespace; `None` when
    /// neither table could be read (the root is gone).
    fn namespace_listeners(root: i32) -> Option<Vec<(PortFamily, ListenRow)>> {
        let mut answered = false;
        let mut rows = Vec::new();
        for (table, family) in TABLES {
            let Ok(text) = std::fs::read_to_string(format!("/proc/{root}/net/{table}")) else {
                continue;
            };
            answered = true;
            rows.extend(
                listen_rows(&text, family)
                    .into_iter()
                    .map(|row| (family, row)),
            );
        }
        answered.then_some(rows)
    }

    /// Socket inode to the lowest pid in `tree` holding it.
    fn socket_owners(tree: &[i32]) -> HashMap<u64, i32> {
        let mut owners = HashMap::new();
        for &pid in tree {
            for inode in socket_inodes(pid) {
                owners
                    .entry(inode)
                    .and_modify(|owner: &mut i32| *owner = (*owner).min(pid))
                    .or_insert(pid);
            }
        }
        owners
    }

    /// The socket inodes among `pid`'s descriptors; none when they cannot
    /// be read.
    fn socket_inodes(pid: i32) -> Vec<u64> {
        let Ok(fds) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
            return Vec::new();
        };
        fds.flatten()
            .filter_map(|fd| std::fs::read_link(fd.path()).ok())
            .filter_map(|link| socket_inode(link.to_str()?))
            .collect()
    }

    fn owned_port(
        family: PortFamily,
        row: ListenRow,
        owners: &HashMap<u64, i32>,
    ) -> Option<ListeningPort> {
        Some(ListeningPort {
            port: row.port,
            address: row.address,
            family,
            pid: *owners.get(&row.inode)?,
        })
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    use phux_core::process::{ListeningPort, PortFamily};

    use super::darwin::{SOCKINFO_TCP, SocketFdInfo, TSI_S_LISTEN};

    /// The listening sockets `tree` holds; `None` when its root's
    /// descriptors cannot be listed (it is gone).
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
}

/// `sys/proc_info.h`'s `socket_fdinfo`, which `libc` does not carry. Only
/// the fields read are named; the rest are sized placeholders, and the
/// layout is pinned against the C header's sizes and offsets below.
#[cfg(target_os = "macos")]
mod darwin {
    /// `SOCKINFO_TCP`: `soi_proto` holds a `tcp_sockinfo`.
    pub(super) const SOCKINFO_TCP: i32 = 2;
    /// `TSI_S_LISTEN`.
    pub(super) const TSI_S_LISTEN: i32 = 1;
    /// `PROC_PIDFDSOCKETINFO`.
    const PROC_PIDFDSOCKETINFO: i32 = 3;

    /// `struct in_sockinfo` (80 bytes).
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct InSockInfo {
        insi_fport: i32,
        pub(super) insi_lport: i32,
        insi_gencnt: u64,
        insi_flags: u32,
        insi_flow: u32,
        insi_vflag: u8,
        insi_ip_ttl: u8,
        rfu_1: u32,
        insi_faddr: [u8; 16],
        /// The `in4in6_addr` / `in6_addr` union, as bytes.
        pub(super) insi_laddr: [u8; 16],
        insi_v4: u8,
        insi_v6: InV6,
    }

    /// `in_sockinfo.insi_v6`.
    #[allow(
        clippy::struct_field_names,
        reason = "the C header's field names, so the layout reads against it"
    )]
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct InV6 {
        in6_hlim: u8,
        in6_cksum: i32,
        in6_ifindex: u16,
        in6_hops: i16,
    }

    /// `struct tcp_sockinfo` (120 bytes).
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct TcpSockInfo {
        pub(super) tcpsi_ini: InSockInfo,
        pub(super) tcpsi_state: i32,
        tcpsi_timer: [i32; 4],
        tcpsi_mss: i32,
        tcpsi_flags: u32,
        rfu_1: u32,
        tcpsi_tp: u64,
    }

    /// `socket_info.soi_proto`; its largest arm, `un_sockinfo`, is 528
    /// bytes.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) union SoiProto {
        pub(super) pri_tcp: TcpSockInfo,
        size: [u64; 66],
    }

    /// `struct socket_info` (768 bytes).
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct SocketInfo {
        /// `struct vinfo_stat`.
        soi_stat: [u64; 17],
        soi_so: u64,
        soi_pcb: u64,
        soi_type: i32,
        soi_protocol: i32,
        pub(super) soi_family: i32,
        /// `soi_options` through `soi_timeo`, then `soi_error`.
        soi_shorts: [u16; 8],
        soi_oobmark: u32,
        /// `soi_rcv` and `soi_snd`: two `struct sockbuf_info`.
        soi_buffers: [u32; 12],
        pub(super) soi_kind: i32,
        rfu_1: u32,
        pub(super) soi_proto: SoiProto,
    }

    /// `struct socket_fdinfo` (792 bytes).
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct SocketFdInfo {
        /// `struct proc_fileinfo`.
        pfi: [u64; 3],
        pub(super) psi: SocketInfo,
    }

    const _: () = {
        use std::mem::{offset_of, size_of};
        assert!(size_of::<InSockInfo>() == 80);
        assert!(offset_of!(InSockInfo, insi_laddr) == 48);
        assert!(size_of::<TcpSockInfo>() == 120);
        assert!(offset_of!(TcpSockInfo, tcpsi_state) == 80);
        assert!(size_of::<SoiProto>() == 528);
        assert!(offset_of!(SocketInfo, soi_family) == 160);
        assert!(offset_of!(SocketInfo, soi_kind) == 232);
        assert!(offset_of!(SocketInfo, soi_proto) == 240);
        assert!(size_of::<SocketInfo>() == 768);
        assert!(offset_of!(SocketFdInfo, psi) == 24);
        assert!(size_of::<SocketFdInfo>() == 792);
    };

    impl SocketFdInfo {
        /// `proc_pidfdinfo(PROC_PIDFDSOCKETINFO)` for `pid`'s `fd`; `None`
        /// on a short write (closed fd, gone pid, `EPERM`).
        pub(super) fn read(pid: i32, fd: i32) -> Option<Self> {
            // SAFETY: plain C data of integers and byte arrays; all-zero is
            // a valid value of every field and union arm.
            let mut info: Self = unsafe { std::mem::zeroed() };
            let size = i32::try_from(size_of::<Self>()).ok()?;
            // SAFETY: `info` is an owned, zeroed, aligned `socket_fdinfo` and
            // `size` is its exact size, so the kernel cannot overrun it.
            let written = unsafe {
                libc::proc_pidfdinfo(
                    pid,
                    fd,
                    PROC_PIDFDSOCKETINFO,
                    std::ptr::addr_of_mut!(info).cast(),
                    size,
                )
            };
            (written >= size).then_some(info)
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod platform {
    use phux_core::process::ListeningPort;

    /// No kernel interface here: no answer, never a guess.
    pub(super) const fn listening_sockets(_root: i32, _tree: &[i32]) -> Option<Vec<ListeningPort>> {
        None
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests")]
mod tests;
