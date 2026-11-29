//! Perf and state queries, including federated satellite state.

use std::collections::{HashMap, HashSet};

use phux_protocol::ids::{ResourceId, SatelliteHost, SessionId, WindowId};
use phux_protocol::wire::frame::{
    Command, CommandResult, CommandValue, ErrorCode, FrameKind, StateScope,
};
use phux_protocol::wire::info::{
    HostInventory, HostSessionInfo, SessionInfo, SessionSnapshot, WindowInfo,
};
use tracing::{debug, warn};

use crate::runtime::commands::results::empty_session_snapshot;
use crate::state::{ClientId, Outbound, SharedState};

/// `GET_PERF`: the server's telemetry as a JSON `phux_perf::PerfReport`,
/// with registry gauges refreshed first; `reset` zeroes metrics afterwards.
pub(crate) fn handle_get_perf(state: &SharedState, reset: bool) -> CommandResult {
    let (sessions, panes) =
        state.with_mut(|s| (s.registry().session_count(), s.registry().terminal_count()));
    let clients = match handle_get_state(state, None, &StateScope::Server) {
        CommandResult::OkWith(CommandValue::State(snapshot)) => snapshot
            .sessions
            .iter()
            .map(|s| u64::from(s.attached_client_count))
            .sum::<u64>(),
        _ => 0,
    };
    crate::perf::SESSIONS.set(u64::try_from(sessions).unwrap_or(u64::MAX));
    crate::perf::PANES.set(u64::try_from(panes).unwrap_or(u64::MAX));
    crate::perf::CLIENTS.set(clients);
    let mut report = crate::perf::report(state);
    report.stream_diagnostics = serde_json::to_value(crate::stream_diagnostics::snapshot()).ok();
    if reset {
        crate::perf::reset(state);
        crate::stream_diagnostics::reset();
    }
    CommandResult::OkWith(CommandValue::Json(report.to_json()))
}

/// `GET_STATE { SERVER }`: the whole-server snapshot in the `ATTACHED`
/// `SessionSnapshot` shape, focused on the most recently touched session.
pub(crate) fn handle_get_state(
    state: &SharedState,
    viewer: Option<ClientId>,
    scope: &StateScope,
) -> CommandResult {
    match scope {
        StateScope::Server => {
            let snapshot = state.with_mut(|s| {
                let focus = s
                    .sessions()
                    .most_recently_touched()
                    .or_else(|| s.fallback_session());
                let mut snapshot = focus
                    .and_then(|sid| s.build_session_snapshot(sid))
                    .unwrap_or_else(empty_session_snapshot);
                // An empty registry still reports listeners for `phux doctor`.
                if snapshot.listeners().is_none() && s.has_remote_listener_report() {
                    snapshot = snapshot.with_listeners(s.remote_listeners());
                }
                // The viewer's journal head at the cut, read under
                // the snapshot's lock.
                let snapshot = snapshot.with_journal_head(Some(s.journal_head_for(viewer)));
                // Only what the viewer may INVENTORY.
                match viewer {
                    Some(viewer) => crate::policy::filter::filter_snapshot(
                        s,
                        viewer,
                        phux_protocol::kinds::Verb::Inventory,
                        snapshot,
                    ),
                    None => snapshot,
                }
            });
            CommandResult::OkWith(CommandValue::State(snapshot))
        }
        _ => CommandResult::error(ErrorCode::InvalidCommand, "unsupported GET_STATE scope"),
    }
}

/// `GET_STATE` with federation aggregation: on a hub, merge every
/// satellite's terminals (retagged `Satellite { host, id }`, queried
/// concurrently) into the local snapshot. Satellite sessions and windows do
/// not merge; each satellite contributes one `HostInventory` row instead,
/// sorted by host (no chaining). An unreachable satellite never fails the
/// aggregate: its row is marked unreachable and the caller gets one
/// uncorrelated `ERROR` before the result.
pub(crate) async fn handle_get_state_federated(
    state: &SharedState,
    viewer: ClientId,
    scope: &StateScope,
    out_tx: &tokio::sync::mpsc::Sender<Outbound>,
) -> CommandResult {
    let local = handle_get_state(state, Some(viewer), scope);
    if !matches!(scope, StateScope::Server) {
        return local;
    }
    // Only the satellites the viewer may inventory are
    // asked, so another host's name and health never reach it.
    let relays: Vec<_> = state.with(|s| {
        s.federation()
            .relays_all()
            .into_iter()
            .filter(|relay| {
                crate::policy::filter::admits_satellite(
                    s,
                    viewer,
                    phux_protocol::kinds::Verb::Inventory,
                    relay.host().as_str(),
                )
            })
            .collect()
    });
    if relays.is_empty() {
        // Non-hub server (or hub with an empty table): the local snapshot
        // is the whole truth, and its empty `hosts` says so.
        return local;
    }
    let CommandResult::OkWith(CommandValue::State(mut snapshot)) = local else {
        return local;
    };
    // Query every satellite concurrently: the aggregate's latency bound
    // is one relay deadline, not one per satellite.
    let queries = relays.into_iter().map(|relay| async move {
        let result = relay
            .command(Command::GetState {
                scope: StateScope::Server,
            })
            .await;
        (relay.host().clone(), result)
    });
    let mut hosts = Vec::new();
    for (host, result) in futures_util::future::join_all(queries).await {
        hosts.push(fold_satellite_state(state, &mut snapshot, host, result, out_tx).await);
    }
    hosts.sort_by(|a, b| a.host.as_str().cmp(b.host.as_str()));
    mirror_federated_agent_metadata(state, &snapshot);
    // The satellites' rows and Terminals, filtered too.
    let snapshot = state.with(|s| {
        crate::policy::filter::filter_snapshot(
            s,
            viewer,
            phux_protocol::kinds::Verb::Inventory,
            snapshot.with_hosts(hosts),
        )
    });
    CommandResult::OkWith(CommandValue::State(snapshot))
}

/// Ask each satellite link to mirror the agent allowlist for every terminal
/// the aggregate just listed (ADR-0136). A terminal the inventory does not
/// name is mirrored later, when a consumer subscribes or reads it.
fn mirror_federated_agent_metadata(
    state: &SharedState,
    snapshot: &phux_protocol::wire::info::SessionSnapshot,
) {
    for resource in &snapshot.resources {
        if !resource.kind.is_terminal() {
            continue;
        }
        let phux_protocol::ids::ResourceId::Satellite { host, id } = &resource.id else {
            continue;
        };
        if let Some(relay) = state.with(|s| s.federation().relay(host)) {
            relay.mirror_terminal(*id);
        }
    }
}

/// Fold one satellite's `GET_STATE` answer into the hub's aggregate: merge
/// its resources into `snapshot` and return its inventory row. An error
/// answer becomes an unreachable row plus the un-correlated degradation
/// `ERROR` pushed ahead of the `COMMAND_RESULT`.
async fn fold_satellite_state(
    state: &SharedState,
    snapshot: &mut phux_protocol::wire::info::SessionSnapshot,
    host: phux_protocol::ids::SatelliteHost,
    result: CommandResult,
    out_tx: &tokio::sync::mpsc::Sender<Outbound>,
) -> phux_protocol::wire::info::HostInventory {
    match result {
        CommandResult::OkWith(CommandValue::State(sat)) => {
            let inventory = satellite_host_inventory(&host, &sat);
            let holders = state.with(|s| {
                sat.resources
                    .iter()
                    .filter_map(|pane| pane.id.local_id())
                    .filter_map(|id| {
                        s.federation()
                            .satellite_lease_holder(&host, id)
                            .map(|holder| (id, holder))
                    })
                    .collect::<std::collections::HashMap<_, _>>()
            });
            merge_satellite_resources(snapshot, &host, sat.resources, &holders);
            inventory
        }
        CommandResult::Error { code, message } => {
            debug!(
                satellite = %host,
                ?code,
                %message,
                "GET_STATE aggregation: satellite contributes nothing"
            );
            let row = phux_protocol::wire::info::HostInventory::unreachable(host, message.clone());
            // Observable degradation, not silence: the same un-correlated
            // typed ERROR shape the relay uses for teardown notification.
            let _ = out_tx
                .send(Outbound::Frame(FrameKind::Error {
                    request_id: None,
                    code,
                    message,
                }))
                .await;
            row
        }
        other => {
            warn!(
                satellite = %host,
                ?other,
                "GET_STATE aggregation: unexpected satellite result shape; skipping"
            );
            phux_protocol::wire::info::HostInventory::unreachable(
                host,
                "satellite answered GET_STATE with an unexpected result",
            )
        }
    }
}

/// Append a satellite's resources to the hub's aggregate, re-tagged into the
/// hub's id space. A Satellite-tagged id is dropped (no chaining).
/// The satellite's window and client ids are its own: `window_id` becomes
/// `WindowId(0)` (no hub window owns the row; the satellite's windows are not
/// aggregated), the input-lease holder becomes the hub consumer in
/// `holders` (the hub's lease ledger) or a foreign id, and viewers become
/// foreign ids, so none can match a hub window or impersonate a hub client.
pub(super) fn merge_satellite_resources(
    snapshot: &mut phux_protocol::wire::info::SessionSnapshot,
    host: &phux_protocol::ids::SatelliteHost,
    resources: Vec<phux_protocol::wire::info::ResourceInfo>,
    holders: &std::collections::HashMap<u32, ClientId>,
) {
    use crate::hub::relay::foreign_client;
    for mut pane in resources {
        let Some(id) = retag_satellite_resource_id(host, Some(&pane.id)) else {
            warn!(
                satellite = %host,
                pane = %pane.id,
                "satellite listed a Satellite-tagged terminal; dropping (no chaining)"
            );
            continue;
        };
        let holder = pane
            .id
            .local_id()
            .and_then(|local| holders.get(&local).copied());
        pane.id = id;
        // ADR-0104: a parent retags by the same rule; a chained one drops.
        pane.parent = retag_satellite_resource_id(host, pane.parent.as_ref());
        pane.window_id = phux_protocol::WindowId::new(0);
        // Satellite-local, so it collides with a hub session of the same id
        // (both start at 1) and clients filed the pane under that hub
        // session (#2051). Membership rides `HostSessionInfo::members`.
        pane.session = None;
        pane.input_holder = pane.input_holder.map(|reported| {
            holder.map_or_else(|| foreign_client(reported), super::super::wire_client)
        });
        for viewer in &mut pane.viewers {
            *viewer = foreign_client(*viewer);
        }
        snapshot.resources.push(pane);
    }
}

/// The inventory row for a satellite that answered: one entry per session it
/// reported, under its own satellite-local id.
pub(super) fn satellite_host_inventory(
    host: &SatelliteHost,
    sat: &SessionSnapshot,
) -> HostInventory {
    let mut members: HashMap<_, SatelliteMembers> = sat
        .sessions
        .iter()
        .map(|session| (session.id, SatelliteMembers::default()))
        .collect();
    let windows = SatelliteWindows::new(&sat.windows, &members);
    let mut first_terminal = HashMap::new();
    for resource in &sat.resources {
        let terminal = resource.kind.is_terminal();
        // Focus fallback picks the first Terminal even when retagging it
        // later drops a chained id.
        if terminal {
            first_terminal
                .entry(resource.window_id)
                .or_insert(&resource.id);
        }
        let Some(id) = retag_satellite_resource_id(host, Some(&resource.id)) else {
            continue;
        };
        // Terminals and older non-Terminals join through their window.
        // An explicit non-Terminal session wins even without a window.
        if let Some(session) = resource.session.filter(|_| !terminal) {
            if let Some(members) = members.get_mut(&session) {
                members.push(id, false);
            }
        } else {
            for session in windows.owners(resource.window_id) {
                if let Some(members) = members.get_mut(&session) {
                    members.push(id.clone(), terminal);
                }
            }
        }
    }

    let sessions = sat
        .sessions
        .iter()
        .map(|session| {
            let active = session_active_resource(session, &windows, &first_terminal);
            let active = retag_satellite_resource_id(host, active);
            let members = members.get(&session.id).cloned().unwrap_or_default();
            HostSessionInfo::new(session.id, session.name.clone())
                .with_created_at_unix_secs(session.created_at_unix_secs)
                .with_window_count(session.window_count)
                .with_pane_count(members.panes)
                .with_attached_client_count(session.attached_client_count)
                .with_active_resource(active)
                .with_members(members.ids)
        })
        .collect();
    HostInventory::reachable(host.clone(), sessions)
}

#[derive(Clone, Default)]
struct SatelliteMembers {
    panes: u16,
    ids: Vec<ResourceId>,
}

impl SatelliteMembers {
    fn push(&mut self, id: ResourceId, terminal: bool) {
        self.panes = self.panes.saturating_add(u16::from(terminal));
        self.ids.push(id);
    }
}

/// Focus uses the first matching window; membership uses every distinct
/// owner of a window id. Normally a window id has only one owner.
#[derive(Default)]
struct SatelliteWindows<'a> {
    by_id: HashMap<WindowId, &'a WindowInfo>,
    by_session: HashMap<SessionId, &'a WindowInfo>,
    additional_owners: HashMap<WindowId, HashSet<SessionId>>,
}

impl<'a> SatelliteWindows<'a> {
    fn new(windows: &'a [WindowInfo], members: &HashMap<SessionId, SatelliteMembers>) -> Self {
        let mut index = Self::default();
        for window in windows {
            index.by_session.entry(window.session_id).or_insert(window);
            let first = index.by_id.entry(window.id).or_insert(window);
            // Unlisted owners have no inventory entry. Excluding them here
            // bounds the duplicate-window expansion by the reported members.
            if first.session_id != window.session_id && members.contains_key(&window.session_id) {
                index
                    .additional_owners
                    .entry(window.id)
                    .or_default()
                    .insert(window.session_id);
            }
        }
        index
    }

    fn owners(&self, window: WindowId) -> impl Iterator<Item = SessionId> + '_ {
        self.by_id
            .get(&window)
            .map(|row| row.session_id)
            .into_iter()
            .chain(
                self.additional_owners
                    .get(&window)
                    .into_iter()
                    .flatten()
                    .copied(),
            )
    }
}

/// A satellite session's remembered focused pane:
/// the session's reported recent input target, else (from a satellite that
/// predates it) the active window's active resource, falling back to the
/// session's first window and then to that window's first Terminal.
fn session_active_resource<'a>(
    session: &'a SessionInfo,
    windows: &SatelliteWindows<'a>,
    first_terminal: &HashMap<WindowId, &'a ResourceId>,
) -> Option<&'a ResourceId> {
    if let Some(recent) = &session.recent_input {
        return Some(recent);
    }
    let window = session
        .active_window
        .and_then(|id| windows.by_id.get(&id))
        .or_else(|| windows.by_session.get(&session.id))?;
    window
        .active_resource
        .as_ref()
        .or_else(|| first_terminal.get(&window.id).copied())
}

/// Retag a satellite's `Local { id }` as `Satellite { host, id }`. A
/// `Satellite`-tagged id has no hub-side form: hub-and-spoke does not chain
///.
fn retag_satellite_resource_id(
    host: &phux_protocol::ids::SatelliteHost,
    id: Option<&phux_protocol::ids::ResourceId>,
) -> Option<phux_protocol::ids::ResourceId> {
    match id? {
        phux_protocol::ids::ResourceId::Local { id } => {
            Some(phux_protocol::ids::ResourceId::satellite(host.clone(), *id))
        }
        phux_protocol::ids::ResourceId::Satellite { .. } => None,
    }
}
