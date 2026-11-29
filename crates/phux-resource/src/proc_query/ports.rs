//! The TCP ports a process tree listens on: sockets in `LISTEN` state that
//! `root` or any descendant holds, read straight from the kernel.
//!
//! Linux reads the tree's socket inodes from `/proc/<pid>/fd` and asks
//! `NETLINK_SOCK_DIAG` which of them listen (`linux`). macOS lists each
//! process's descriptors and reads every socket's TCP state through libproc
//! (`macos`). Elsewhere there is no answer. Nothing is spawned and no
//! tool output is parsed.

use phux_core::process::PortsRecord;

/// The TCP ports `root`'s process tree listens on, sorted and merged
/// ([`PortsRecord::normalized`]).
///
/// `None` is "no answer": an impossible or vanished `root`, a root whose
/// descriptors this process may not read, or a platform other than Linux
/// and macOS. A descendant that cannot be inspected (it exited mid-walk, or
/// belongs to another user) is skipped.
#[must_use]
pub fn listening_ports(root: i32) -> Option<PortsRecord> {
    if root <= 0 {
        return None;
    }
    let tree = super::tree::process_tree(root);
    platform::listening_sockets(root, &tree).map(PortsRecord::normalized)
}

#[cfg_attr(
    not(target_os = "linux"),
    allow(
        dead_code,
        reason = "compiled everywhere so the parser is covered off a Linux CI leg"
    )
)]
mod proc_net;

#[cfg_attr(
    not(target_os = "linux"),
    allow(
        dead_code,
        reason = "compiled everywhere so the codec is covered off a Linux CI leg"
    )
)]
mod sock_diag;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;

#[cfg(target_os = "macos")]
mod darwin;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;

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
