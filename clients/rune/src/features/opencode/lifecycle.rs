//! Lifecycle retirement for OpenCode timelines: client absence or terminal
//! status (`Failed`/`Closed`), server incarnation changes, machine switches,
//! window teardown, off-screen selection changes, and turning the lab off
//! while a timeline pane is held on screen.

use phux_config_core::labs::OPENCODE_TIMELINE;
use phux_protocol::ids::ResourceId;

use super::view::{on_screen, shows};
use crate::desk::Desk;

/// Collect currently held viewless resource ids (`shown`, `wanted`, `others`).
fn viewless_candidates(desk: &Desk) -> Vec<ResourceId> {
    let mut candidates = Vec::new();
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
    candidates
}

/// Whether `id` is currently known as an OpenCode agent session, either by the
/// live tracker (even if topology changed) or by cached topology.
fn is_opencode_candidate(desk: &Desk, id: &ResourceId) -> bool {
    desk.features.opencode.live.tracks(id)
        || desk.connection.topology.as_ref().is_some_and(|topology| {
            topology
                .agent_sessions
                .iter()
                .any(|agent| &agent.id == id && super::native_id(agent).is_some())
        })
}

/// Capture and retire every held viewless OpenCode selection before resetting
/// `Live` across a changed server incarnation or machine switch. Never falls
/// back to an old numeric parent terminal id from the previous incarnation.
fn retire_viewless_for_incarnation(desk: &mut Desk) -> bool {
    let ids: Vec<ResourceId> = viewless_candidates(desk)
        .into_iter()
        .filter(|id| is_opencode_candidate(desk, id))
        .collect();
    let mut retired = false;
    for id in ids {
        retired |= desk.retire_undrawn_pane(&id, None);
    }
    retired
}

/// Retire credentials, connections, queued answers, and transcripts whenever
/// the client is absent/terminal (`Failed`/`Closed`), its server incarnation
/// changed, or the machine changed. Switching machines also clears unsent
/// drafts and attachments so nothing carries over by native id.
pub(super) fn sync_source(desk: &mut Desk) -> bool {
    let terminal = desk.connection_terminal();
    let client = (!terminal)
        .then(|| desk.connection.client.clone())
        .flatten();
    let server = client.as_ref().and_then(|_| desk.server_identity());
    let current_machine = (desk.machine_generation(), desk.machines.current.clone());
    let machine_changed = desk
        .features
        .opencode
        .machine
        .as_ref()
        .is_some_and(|held| held != &current_machine);
    let incarnation_changed = !machine_changed
        && desk
            .features
            .opencode
            .live
            .incarnation_changed(client.as_ref(), server.as_deref());

    // Capture and retire any held viewless OpenCode selection BEFORE resetting
    // `Live` (which forgets `live.tracks`) and with `fallback = None` so an
    // old numeric ResourceId is never recycled onto the new incarnation.
    let mut retired = false;
    if machine_changed || incarnation_changed {
        retired |= retire_viewless_for_incarnation(desk);
    }

    let oc = &mut desk.features.opencode;
    if oc.machine.is_none() || machine_changed {
        oc.machine = Some(current_machine);
    }
    if machine_changed {
        oc.live.reset();
        let _ = oc.live.keep(client.as_ref(), server.as_deref());
        oc.forget_machine();
        return true;
    }
    let will_reset = !oc
        .live
        .matches_source_or_adopts(client.as_ref(), server.as_deref());
    if will_reset {
        let (receipts, _) = oc.live.drain_all_receipts();
        oc.fold_retiring_receipts(receipts);
    }
    if oc.live.keep(client.as_ref(), server.as_deref()) {
        oc.forget();
        return true;
    }
    if terminal && oc.has_connection_state() {
        let (receipts, _) = oc.live.drain_all_receipts();
        oc.fold_retiring_receipts(receipts);
        oc.live.reset();
        oc.forget();
        return true;
    }
    retired
}

/// Evict any viewless OpenCode pane that is no longer drawn (for example,
/// when `[labs] opencode-timeline` turns off), returning to its live parent
/// terminal (without clobbering unrelated `wanted`) or letting the window pick
/// a live terminal fallback. Also clears connection-scoped compose and
/// transcript state on lab-off while preserving unsent same-source drafts.
pub(super) fn retire_undrawn(desk: &mut Desk) -> bool {
    let mut retired = false;
    for id in viewless_candidates(desk) {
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
    if !desk.labs.enabled(OPENCODE_TIMELINE) {
        let oc = &mut desk.features.opencode;
        let changed = oc.has_connection_state();
        if changed {
            let (receipts, _) = oc.live.drain_all_receipts();
            oc.fold_retiring_receipts(receipts);
            oc.live.clear_panes();
            oc.forget();
        }
        // Unconfirmed delivery belongs to the same-source draft, not to
        // the retired write lane. Show it again if the lab is re-enabled.
        return retired || changed;
    }
    retired
}

/// Synchronously revoke front focus and write access for panes that left the
/// screen, parking same-source open panes warm for fast return while dropping
/// any pane removed from topology or non-open. Any already-arrived write
/// receipts on truly retiring connections are folded first.
fn prune_offscreen(desk: &mut Desk) -> bool {
    let oc = &desk.features.opencode;
    if !oc.live.has_panes() && oc.front.is_none() && oc.active.is_none() {
        return false;
    }
    let panes = on_screen(desk);
    let shown = desk.shown_resource().cloned();
    let live_ids: Option<std::collections::HashSet<ResourceId>> = desk
        .connection
        .topology
        .as_ref()
        .map(|t| t.agent_sessions.iter().map(|a| a.id.clone()).collect());
    let now = std::time::Instant::now();
    let oc = &mut desk.features.opencode;
    let (pruned, receipts, retiring_sessions) =
        oc.live.retain_panes(&panes, live_ids.as_ref(), now);
    let drained = oc.fold_retiring_receipts(receipts);
    oc.mark_gapped(&retiring_sessions);
    let dropped_front = oc
        .front
        .take_if(|front| shown.as_ref() != Some(front))
        .is_some();
    let dropped_active = oc
        .active
        .take_if(|active| !panes.iter().any(|(_, native)| native == active))
        .is_some();
    if dropped_front || oc.front.is_none() {
        oc.clear_media_fetcher();
    }
    drained || pruned || dropped_front || dropped_active
}

/// Window-local retirement before a client is required: runs even when
/// disconnected (`client == None`), synchronously on connection replacement,
/// selection changes, and lab toggles.
pub(crate) fn before_poll(desk: &mut Desk) -> bool {
    let mut changed = super::launch::retire(desk);
    changed |= sync_source(desk);
    changed |= retire_undrawn(desk);
    changed |= prune_offscreen(desk);
    changed
}

/// Window teardown: immediately drop all connections, credentials, queued
/// endpoint answers, transcripts, and drafts.
pub(crate) fn shutdown(desk: &mut Desk) {
    let oc = &mut desk.features.opencode;
    oc.live.reset();
    oc.forget_machine();
    oc.machine = None;
    oc.launch = super::launch::Launch::default();
}
