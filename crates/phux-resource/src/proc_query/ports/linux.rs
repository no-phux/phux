//! Linux: the tree's socket inodes first (`/proc/<pid>/fd/*` links), then
//! which of them listen. A tree that holds no socket costs one `readdir`
//! per process and reads no socket table at all.
//!
//! The listeners come from the tables under `/proc/<root>/net`, which answer
//! for the root's own network namespace.

use std::collections::HashMap;

use phux_core::process::{ListeningPort, PortFamily};

use super::proc_net::{ListenRow, listen_rows, socket_inode};

/// The socket tables, each with its sockets' family.
const TABLES: [(&str, PortFamily); 2] = [("tcp", PortFamily::Ipv4), ("tcp6", PortFamily::Ipv6)];

/// The listening sockets `tree` holds; `None` when its root's descriptors
/// cannot be read (it is gone, or runs as another user).
pub(super) fn listening_sockets(root: i32, tree: &[i32]) -> Option<Vec<ListeningPort>> {
    let owners = socket_owners(tree)?;
    if owners.is_empty() {
        return Some(Vec::new());
    }
    Some(
        namespace_tables(root)?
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
