//! Lifecycle retirement for OpenCode timelines: client absence, server
//! incarnation changes, machine switches, window teardown, and turning the
//! lab off while a timeline pane is held on screen.

use std::time::Instant;

use phux_config_core::labs::OPENCODE_TIMELINE;
use phux_protocol::ids::ResourceId;

use super::view::{on_screen, shows};
use crate::desk::Desk;

/// Retire credentials, connections, queued answers, and transcripts whenever
/// the client, server incarnation, or machine changed. Switching machines also
/// clears unsent drafts and attachments so nothing carries over by native id.
pub(super) fn sync_source(desk: &mut Desk) -> bool {
    let client = desk.connection.client.clone();
    let server = desk.server_identity();
    let current_machine = (desk.machine_generation(), desk.machines.current.clone());
    let oc = &mut desk.features.opencode;
    let machine_changed = oc
        .machine
        .as_ref()
        .is_some_and(|held| held != &current_machine);
    if oc.machine.is_none() || machine_changed {
        oc.machine = Some(current_machine);
    }
    if machine_changed {
        oc.live.reset();
        let _ = oc.live.keep(client.as_ref(), server.as_deref());
        oc.forget_machine();
        return true;
    }
    if oc.live.keep(client.as_ref(), server.as_deref()) {
        oc.forget();
        return true;
    }
    false
}

/// Evict any viewless OpenCode pane that is no longer drawn (for example,
/// when `[labs] opencode-timeline` turns off), returning to its live parent
/// terminal or letting the window pick a live terminal fallback.
pub(super) fn retire_undrawn(desk: &mut Desk) -> bool {
    let mut candidates: Vec<ResourceId> = Vec::new();
    if let Some(shown) = desk
        .connection
        .shown
        .as_ref()
        .filter(|shown| shown.view.is_none())
    {
        candidates.push(shown.resource.clone());
    }
    if let Some((wanted, _)) = desk.connection.wanted.as_ref()
        && !candidates.contains(wanted)
    {
        candidates.push(wanted.clone());
    }
    for (id, view) in &desk.connection.others {
        if view.is_none() && !candidates.contains(id) {
            candidates.push(id.clone());
        }
    }
    let mut retired = false;
    for id in candidates {
        if shows(desk, &id) {
            continue;
        }
        let listed = desk.connection.topology.as_ref().and_then(|topology| {
            topology
                .agent_sessions
                .iter()
                .find(|agent| agent.id == id && super::native_id(agent).is_some())
                .map(|agent| {
                    agent
                        .parent
                        .clone()
                        .filter(|parent| topology.pane(parent).is_some())
                })
        });
        let tracked = desk.features.opencode.live.tracks(&id);
        let Some(parent) = listed.or_else(|| tracked.then_some(None)) else {
            continue;
        };
        retired |= desk.retire_undrawn_pane(&id, parent);
    }
    let oc = &desk.features.opencode;
    let active_state = oc.active.is_some() || oc.front.is_some() || oc.live.has_panes();
    if retired || (active_state && !desk.labs.enabled(OPENCODE_TIMELINE)) {
        let panes = on_screen(desk);
        let oc = &mut desk.features.opencode;
        let pruned = oc.live.show(&panes, Instant::now());
        if panes.is_empty() && (oc.active.is_some() || oc.front.is_some()) {
            oc.active = None;
            oc.front = None;
            return true;
        }
        retired |= pruned;
    }
    retired
}

/// Window-local retirement before a client is required: runs even when
/// disconnected (`client == None`) and immediately on lab toggles.
pub(crate) fn before_poll(desk: &mut Desk) -> bool {
    let mut changed = sync_source(desk);
    changed |= retire_undrawn(desk);
    changed
}

/// Window teardown: immediately drop all connections, credentials, queued
/// endpoint answers, transcripts, and drafts.
pub(crate) fn shutdown(desk: &mut Desk) {
    let oc = &mut desk.features.opencode;
    oc.live.reset();
    oc.forget_machine();
    oc.machine = None;
}
