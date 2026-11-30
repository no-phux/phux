//! Linux: the tree's socket inodes first (`/proc/<pid>/fd/*` links), then
//! which of them listen. A tree that holds no socket costs one `readdir`
//! per process and reads no socket table at all.
//!
//! The listeners come from `NETLINK_SOCK_DIAG` filtered to `LISTEN`, which
//! scales with the host's listening sockets rather than all of its
//! connections. The tables under `/proc/<root>/net` are the fallback: for a
//! tree in another network namespace (the netlink socket answers for the
//! server's), or a kernel that refuses the dump.

use std::collections::HashMap;
use std::os::unix::fs::MetadataExt as _;

use phux_core::process::{ListeningPort, PortFamily};

use super::proc_net::{ListenRow, listen_rows, socket_inode};
use super::sock_diag;

/// The tables of the fallback, each with its sockets' family.
const TABLES: [(&str, PortFamily); 2] = [("tcp", PortFamily::Ipv4), ("tcp6", PortFamily::Ipv6)];

/// The listening sockets `tree` holds; `None` when its root's descriptors
/// cannot be read (it is gone, or runs as another user).
pub(super) fn listening_sockets(root: i32, tree: &[i32]) -> Option<Vec<ListeningPort>> {
    let owners = socket_owners(tree)?;
    if owners.is_empty() {
        return Some(Vec::new());
    }
    let listeners = if shares_our_network_namespace(root) {
        sock_diag::listeners().or_else(|| namespace_tables(root))
    } else {
        namespace_tables(root)
    }?;
    Some(
        listeners
            .into_iter()
            .filter_map(|row| owned_port(row, &owners))
            .collect(),
    )
}

/// Socket inode to the lowest pid in `tree` holding it; `None` when the
/// root's descriptors cannot be read. A descendant that cannot be read is
/// skipped.
fn socket_owners(tree: &[i32]) -> Option<HashMap<u64, i32>> {
    let (root, descendants) = tree.split_first()?;
    let mut owners = HashMap::new();
    note_owner(&mut owners, *root, socket_inodes(*root)?);
    for &pid in descendants {
        note_owner(&mut owners, pid, socket_inodes(pid).unwrap_or_default());
    }
    Some(owners)
}

fn note_owner(owners: &mut HashMap<u64, i32>, pid: i32, inodes: Vec<u64>) {
    for inode in inodes {
        owners
            .entry(inode)
            .and_modify(|owner| *owner = (*owner).min(pid))
            .or_insert(pid);
    }
}

/// The socket inodes among `pid`'s descriptors.
fn socket_inodes(pid: i32) -> Option<Vec<u64>> {
    let fds = std::fs::read_dir(format!("/proc/{pid}/fd")).ok()?;
    Some(
        fds.flatten()
            .filter_map(|fd| std::fs::read_link(fd.path()).ok())
            .filter_map(|link| socket_inode(link.to_str()?))
            .collect(),
    )
}

/// Whether `root` is in this server's network namespace, where the netlink
/// socket's answer applies. An unreadable namespace link is "no".
fn shares_our_network_namespace(root: i32) -> bool {
    let namespace = |path: &str| {
        std::fs::metadata(path)
            .ok()
            .map(|meta| (meta.dev(), meta.ino()))
    };
    namespace("/proc/self/ns/net")
        .is_some_and(|ours| namespace(&format!("/proc/{root}/ns/net")) == Some(ours))
}

/// Every `LISTEN` row of `root`'s namespace tables; `None` when neither
/// could be read.
fn namespace_tables(root: i32) -> Option<Vec<ListenRow>> {
    let mut answered = false;
    let mut rows = Vec::new();
    for (table, family) in TABLES {
        let Ok(text) = std::fs::read_to_string(format!("/proc/{root}/net/{table}")) else {
            continue;
        };
        answered = true;
        rows.extend(listen_rows(&text, family));
    }
    answered.then_some(rows)
}

fn owned_port(row: ListenRow, owners: &HashMap<u64, i32>) -> Option<ListeningPort> {
    Some(ListeningPort {
        port: row.port,
        address: row.address,
        family: row.family,
        pid: *owners.get(&row.inode)?,
    })
}

/// Both listener sources, for the live test to compare.
#[cfg(test)]
pub(super) fn sources(root: i32) -> (Option<Vec<ListenRow>>, Option<Vec<ListenRow>>) {
    (sock_diag::listeners(), namespace_tables(root))
}
