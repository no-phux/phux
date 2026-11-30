//! `sys/proc_info.h`'s `socket_fdinfo`, which `libc` does not carry. Only
//! the fields read are named; the rest are sized placeholders, and the
//! layout is pinned against the C header's sizes and offsets below.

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
