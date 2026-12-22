//! Which pane a local process runs in, by its ancestors.

use std::collections::HashMap;

use phux_protocol::ids::ResourceId;
use phux_resource::proc_query::{Ancestry, ancestry};

use crate::state::ServerState;

/// Where a process runs.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum PeerPane {
    /// In this pane.
    In(ResourceId),
    /// In no pane.
    Outside,
    /// Not all of its ancestors could be read.
    Unknown,
}

/// The pane process `pid` runs in: the one whose child is an ancestor of it,
/// or leads its session. A hint only: any process of this user can arrange
/// to look like a pane's.
pub(super) fn pane_of_process(s: &ServerState, pid: i32) -> PeerPane {
    let Ancestry { pids, complete } = ancestry(pid);
    let children: HashMap<i32, _> = s
        .resources()
        .resource_ids()
        .into_iter()
        // A child (an agent session) is never the pane itself.
        .filter(|pane| s.resource_parent(*pane).is_none())
        .filter_map(|pane| {
            let activation = s.registry().record(pane)?.activation.as_ref()?;
            let child = activation
                .host_proc
                .filter(|_| activation.state.is_current())?;
            Some((child.pid, pane))
        })
        .collect();
    let pane = pids.iter().find_map(|pid| children.get(pid));
    match pane.and_then(|pane| s.idspace.resource_wire(*pane)) {
        Some(wire) => PeerPane::In(wire.clone()),
        None if complete => PeerPane::Outside,
        None => PeerPane::Unknown,
    }
}
