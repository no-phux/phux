use phux_protocol::ids::{ResourceId, ResourceKind, SatelliteHost};
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};
use phux_protocol::{SessionId, WindowId};

use super::satellite_host_inventory;

/// A satellite snapshot with two sessions: `build` (two windows, three
/// terminals, one agent-session child) and `logs` (one window whose
/// remembered focus is unset).
fn satellite_snapshot() -> SessionSnapshot {
    let build = SessionId::new(1);
    let logs = SessionId::new(2);
    SessionSnapshot::new(build, WindowId::new(10), ResourceId::local(100))
        .with_sessions(vec![
            SessionInfo::new(build, "build")
                .with_window_count(2)
                .with_attached_client_count(1)
                .with_active_window(Some(WindowId::new(11))),
            SessionInfo::new(logs, "logs").with_window_count(1),
        ])
        .with_windows(vec![
            WindowInfo::new(WindowId::new(10), build, "a")
                .with_active_resource(Some(ResourceId::local(100))),
            WindowInfo::new(WindowId::new(11), build, "b")
                .with_active_resource(Some(ResourceId::local(102))),
            WindowInfo::new(WindowId::new(20), logs, "tail"),
        ])
        .with_resources(vec![
            ResourceInfo::new(ResourceId::local(100), WindowId::new(10), 80, 24),
            ResourceInfo::new(ResourceId::local(101), WindowId::new(10), 80, 24),
            ResourceInfo::new(ResourceId::local(102), WindowId::new(11), 80, 24),
            ResourceInfo::resource(ResourceId::local(103), ResourceKind::AgentSession)
                .with_parent(Some(ResourceId::local(100))),
            ResourceInfo::new(ResourceId::local(200), WindowId::new(20), 80, 24),
        ])
}

/// Sessions keep their satellite-local ids and names; counts come from
/// the satellite's own windows; the active pane is re-tagged for the hub.
#[test]
fn inventory_lists_satellite_sessions_without_renumbering() {
    let host = SatelliteHost::from("edge");
    let row = satellite_host_inventory(&host, &satellite_snapshot());

    assert!(row.is_reachable());
    assert_eq!(row.host, host);
    let build = &row.sessions[0];
    assert_eq!(build.id, SessionId::new(1), "satellite-local id, verbatim");
    assert_eq!(build.name, "build");
    assert_eq!(build.window_count, 2);
    assert_eq!(build.pane_count, 3, "agent sessions are not panes");
    assert_eq!(build.attached_client_count, 1);
    assert_eq!(
        build.active_resource,
        Some(ResourceId::satellite(host.clone(), 102)),
        "the active window's active pane, re-tagged"
    );
    assert_eq!(
        build.members,
        [100, 101, 102].map(|id| ResourceId::satellite(host.clone(), id)),
        "every terminal of the session, re-tagged; the agent child is not one"
    );
    let logs = &row.sessions[1];
    assert_eq!(logs.pane_count, 1);
    assert_eq!(logs.members, [ResourceId::satellite(host.clone(), 200)]);
    assert_eq!(
        logs.active_resource,
        Some(ResourceId::satellite(host, 200)),
        "no remembered focus falls back to the first window's first terminal"
    );
}

/// A non-Terminal resource joins the session its `session` facet names;
/// it sits in no window, and it is no pane.
#[test]
fn inventory_members_include_documents_their_session_names() {
    let host = SatelliteHost::from("edge");
    let mut sat = satellite_snapshot();
    let in_session = |id, kind, session| {
        let mut info = ResourceInfo::resource(ResourceId::local(id), kind);
        info.session = Some(SessionId::new(session));
        info
    };
    sat.resources.extend([
        in_session(104, ResourceKind::AccessibilityTree, 1),
        in_session(105, ResourceKind::PixelSurface, 1),
        in_session(201, ResourceKind::Document, 2),
    ]);
    let row = satellite_host_inventory(&host, &sat);
    let (build, logs) = (&row.sessions[0], &row.sessions[1]);
    assert_eq!(
        build.members,
        [100, 101, 102, 104, 105].map(|id| ResourceId::satellite(host.clone(), id)),
    );
    assert_eq!(build.pane_count, 3, "documents are not panes");
    assert_eq!(
        logs.members,
        [200, 201].map(|id| ResourceId::satellite(host.clone(), id))
    );
    assert_eq!(logs.pane_count, 1);
}

/// A satellite's window and client ids are its own. A merged
/// row names no hub window (so `window:N` selectors never reach it) and
/// no hub client: the input holder is the hub's lease-ledger holder or a
/// foreign id, and viewers are foreign ids.
#[test]
fn merged_satellite_rows_carry_no_satellite_window_or_client_ids() {
    use phux_protocol::ClientId as WireClientId;
    let host = SatelliteHost::from("edge");
    let mut aggregate =
        SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(1));
    let mut held = ResourceInfo::new(ResourceId::local(100), WindowId::new(1), 80, 24)
        .with_viewers(vec![WireClientId::new(2)]);
    held.input_holder = Some(WireClientId::new(3));
    // Satellite-local session 1 is not the hub's session 1 (#2051).
    held.session = Some(SessionId::new(1));
    let mut foreign = ResourceInfo::new(ResourceId::local(101), WindowId::new(1), 80, 24);
    foreign.input_holder = Some(WireClientId::new(3));
    let holders = std::collections::HashMap::from([(100, crate::state::ClientId(7))]);
    super::merge_satellite_resources(&mut aggregate, &host, vec![held, foreign], &holders);

    let [held, foreign] = aggregate.resources.as_slice() else {
        panic!("two merged rows: {:?}", aggregate.resources);
    };
    for row in [held, foreign] {
        assert_eq!(row.window_id, WindowId::new(0), "no hub window owns it");
        assert_eq!(row.session, None, "no hub session owns it");
    }
    assert_eq!(
        held.input_holder,
        Some(WireClientId::new(7)),
        "the ledger holder"
    );
    assert_eq!(
        held.viewers,
        vec![crate::hub::relay::foreign_client(WireClientId::new(2))]
    );
    assert_eq!(
        foreign.input_holder,
        Some(crate::hub::relay::foreign_client(WireClientId::new(3))),
        "a satellite-local holder never reads as hub client 3"
    );
}

/// A satellite that reports a Satellite-tagged active pane (chaining)
/// yields no active pane rather than an unroutable id.
#[test]
fn chained_active_pane_is_dropped() {
    let session = SessionId::new(1);
    let chained = ResourceId::satellite(SatelliteHost::from("deeper"), 5);
    let sat = SessionSnapshot::new(session, WindowId::new(1), chained.clone())
        .with_sessions(vec![SessionInfo::new(session, "s").with_window_count(1)])
        .with_windows(vec![
            WindowInfo::new(WindowId::new(1), session, "w").with_active_resource(Some(chained)),
        ]);
    let row = satellite_host_inventory(&SatelliteHost::from("edge"), &sat);
    assert_eq!(row.sessions[0].active_resource, None);
}

/// A satellite that reports the session's recent input target
/// (`SESSION_STATE.recent_input`) is read over its legacy window.
#[test]
fn reported_recent_input_wins_over_the_legacy_window() {
    let host = SatelliteHost::from("edge");
    let mut sat = satellite_snapshot();
    sat.sessions[0] = sat.sessions[0]
        .clone()
        .with_recent_input(Some(ResourceId::local(101)));
    let row = satellite_host_inventory(&host, &sat);
    assert_eq!(
        row.sessions[0].active_resource,
        Some(ResourceId::satellite(host, 101))
    );
}

#[test]
fn duplicate_windows_join_once_per_owner_and_keep_resource_order() {
    let host = SatelliteHost::from("edge");
    let mut sat = satellite_snapshot();
    let build = SessionId::new(1);
    let logs = SessionId::new(2);
    let window = WindowId::new(10);
    sat.sessions[0].active_window = Some(window);
    // No matching active window: use the first row belonging to logs.
    sat.sessions[1].active_window = Some(WindowId::new(91));
    // The same window id can contribute to each distinct owning session.
    // Active lookup by id takes the first row; fallback by session uses
    // that session's first row, even with a non-unique window id.
    sat.windows.insert(
        1,
        WindowInfo::new(window, logs, "legacy logs")
            .with_active_resource(Some(ResourceId::local(101))),
    );
    sat.windows.push(
        WindowInfo::new(window, build, "duplicate build")
            .with_active_resource(Some(ResourceId::local(102))),
    );
    sat.windows
        .push(WindowInfo::new(window, logs, "duplicate logs"));

    // A Terminal's explicit session is ignored.
    sat.resources[0].session = Some(logs);
    let mut legacy = ResourceInfo::resource(ResourceId::local(105), ResourceKind::Document);
    legacy.window_id = window;
    sat.resources.insert(1, legacy);
    let mut explicit = ResourceInfo::resource(ResourceId::local(106), ResourceKind::Document)
        .with_session(Some(logs));
    explicit.window_id = window;
    sat.resources.insert(2, explicit);
    sat.resources.push(
        ResourceInfo::resource(ResourceId::local(107), ResourceKind::Document)
            .with_session(Some(logs)),
    );
    sat.resources.push(ResourceInfo::new(
        ResourceId::satellite("chained", 108),
        window,
        80,
        24,
    ));
    // An explicit session that is not reported does not fall back to its window.
    let mut unlisted = ResourceInfo::resource(ResourceId::local(109), ResourceKind::Document)
        .with_session(Some(SessionId::new(99)));
    unlisted.window_id = window;
    sat.resources.push(unlisted);

    let row = satellite_host_inventory(&host, &sat);
    let (build, logs) = (&row.sessions[0], &row.sessions[1]);
    let tagged = |id| ResourceId::satellite(host.clone(), id);
    assert_eq!(build.members, [100, 105, 101, 102].map(tagged));
    assert_eq!(logs.members, [100, 105, 106, 101, 200, 107].map(tagged));
    assert_eq!((build.pane_count, logs.pane_count), (3, 3));
    assert_eq!(build.active_resource, Some(tagged(100)));
    assert_eq!(logs.active_resource, Some(tagged(101)));
}

#[test]
fn a_chained_recent_or_first_terminal_does_not_fall_through() {
    let host = SatelliteHost::from("edge");
    let mut sat = satellite_snapshot();
    let chained = ResourceId::satellite("chained", 420);
    // Build has a valid active window; recent still wins and is dropped.
    sat.sessions[0].recent_input = Some(chained.clone());
    // Logs has no reported active resource, and its first matching
    // Terminal predates the local one in the resource list.
    sat.resources
        .insert(0, ResourceInfo::new(chained, WindowId::new(20), 80, 24));
    let row = satellite_host_inventory(&host, &sat);
    assert_eq!(row.sessions[0].active_resource, None);
    assert_eq!(row.sessions[1].active_resource, None);
    assert_eq!(row.sessions[1].members, [ResourceId::satellite(host, 200)]);
}

/// A satellite that goes quiet (its server restarted, and the link has not
/// noticed) costs the caller its row, not the whole answer: the hub replies
/// inside the CLI's default 10 s reply deadline (#4026).
#[tokio::test(start_paused = true)]
async fn a_quiet_satellite_does_not_hold_up_the_rest_of_the_inventory() {
    use phux_protocol::wire::frame::{CommandResult, CommandValue, ErrorCode, FrameKind};

    use crate::hub::relay::{HubRelays, RelayHandle, RelayRequest};
    use crate::state::{ClientId, Outbound, SharedState};

    let state = SharedState::new();
    let relays = HubRelays::default();
    let (healthy, mut healthy_mailbox) = RelayHandle::new(SatelliteHost::from("healthy"));
    // Its mailbox stays open, and nothing ever answers.
    let (quiet, _quiet_mailbox) = RelayHandle::new(SatelliteHost::from("quiet"));
    relays.insert(healthy);
    relays.insert(quiet);
    state.with_mut(|s| s.federation_mut().set_relays(relays));
    let (out_tx, mut out_rx) = tokio::sync::mpsc::channel(8);

    let started = tokio::time::Instant::now();
    let answer = async {
        let queued = healthy_mailbox.requests.recv().await.expect("asked");
        let RelayRequest::Command { reply, .. } = queued.request else {
            panic!("expected a relayed GET_STATE");
        };
        reply
            .send(CommandResult::OkWith(CommandValue::State(
                satellite_snapshot(),
            )))
            .expect("the hub is waiting");
    };
    let (result, ()) = tokio::join!(
        super::state_query::handle_get_state_federated(
            &state,
            ClientId(1),
            &phux_protocol::wire::frame::StateScope::Server,
            &out_tx,
        ),
        answer,
    );

    let waited = started.elapsed();
    assert!(waited < std::time::Duration::from_secs(10), "{waited:?}");
    let CommandResult::OkWith(CommandValue::State(snapshot)) = result else {
        panic!("a quiet satellite failed the aggregate: {result:?}");
    };
    let rows: Vec<_> = snapshot
        .hosts()
        .iter()
        .map(|row| (row.host.as_str(), row.is_reachable()))
        .collect();
    assert_eq!(rows, [("healthy", true), ("quiet", false)]);
    assert_eq!(snapshot.hosts()[0].sessions.len(), 2);
    assert!(matches!(
        out_rx.try_recv(),
        Ok(Outbound::Frame(FrameKind::Error {
            request_id: None,
            code: ErrorCode::SatelliteUnreachable,
            message,
        })) if message.starts_with("satellite quiet did not answer ")
    ));
}
