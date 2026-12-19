//! A session switched away detaches its terminals, and coming back streams
//! them anew. Ending the selected session lands on another session, whose
//! terminals were captured on a visit before: they open, not stall.

use std::sync::Arc;

use phux_client_runtime::control::{ControlOptions, ControlPlane, SessionRecovery};
use phux_client_runtime::{Client, Runtime};
use phux_protocol::ids::{ResourceId, SessionId, WindowId};
use phux_protocol::wire::frame::{AttachTarget, Command, CommandResult, CommandValue, FrameKind};
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};

use crate::desk::Desk;
use crate::test_support::drive::poll_at;
use crate::wire_fixture::{answer, attached, bootstrap, outbound as sent};

fn id(n: u32) -> ResourceId {
    ResourceId::local(n)
}

/// Sessions by id and name, each holding its terminals in one window.
fn inventory(sessions: &[(u32, &str, &[u32])]) -> SessionSnapshot {
    let (first, window) = (SessionId::new(sessions[0].0), WindowId::new(sessions[0].0));
    let mut snapshot = SessionSnapshot::new(first, window, id(sessions[0].2[0]));
    for (n, name, terminals) in sessions {
        let (session, window) = (SessionId::new(*n), WindowId::new(*n));
        let front = Some(id(terminals[0]));
        snapshot.sessions.push(SessionInfo::new(session, *name));
        snapshot
            .windows
            .push(WindowInfo::new(window, session, "shell").with_active_resource(front));
        for terminal in *terminals {
            let info = ResourceInfo::new(id(*terminal), window, 80, 24);
            snapshot.resources.push(info.with_session(Some(session)));
        }
    }
    snapshot
}

/// The server answers what the window asked: the inventory, and each
/// subscription with a new stream (`round` apart from the last) saying
/// `round`.
fn serve(client: &Client, round: u64, listed: &SessionSnapshot) {
    for frame in sent(client) {
        if let FrameKind::Attach {
            attach_id, target, ..
        } = frame
        {
            let target_session = match target {
                AttachTarget::ById(session) => session,
                AttachTarget::ByName(name) => listed
                    .sessions
                    .iter()
                    .find(|s| s.name == name)
                    .map_or(listed.focused_session, |s| s.id),
                _ => listed.focused_session,
            };
            let mut snapshot = listed.clone();
            snapshot.focused_session = target_session;
            if let Some(window) = snapshot
                .windows
                .iter()
                .find(|w| w.session_id == target_session)
            {
                snapshot.focused_window = window.id;
                if let Some(active) = window.active_resource.clone() {
                    snapshot.focused_resource = active;
                }
            }
            let session_terminals: Vec<_> = snapshot
                .resources
                .iter()
                .filter(|r| r.session == Some(target_session))
                .map(|r| r.id.clone())
                .collect();
            attached(client, attach_id, snapshot);
            let says = format!("round {round}");
            for terminal_id in session_terminals {
                let n = u64::from(terminal_id.local_id().unwrap());
                bootstrap(
                    client,
                    &terminal_id,
                    [round * 10 + n, 1],
                    [80, 24],
                    says.as_bytes(),
                );
            }
            client.feed(FrameKind::AttachReady { attach_id }).unwrap();
            continue;
        }
        let FrameKind::Command {
            request_id,
            command,
        } = frame
        else {
            continue;
        };
        match command {
            Command::GetState { .. } => {
                answer(client, request_id, CommandValue::State(listed.clone()));
            }
            Command::AttachResource { terminal_id, .. } => {
                let result = CommandResult::Ok;
                client
                    .feed(FrameKind::CommandResult { request_id, result })
                    .unwrap();
                let n = u64::from(terminal_id.local_id().unwrap());
                let says = format!("round {round}");
                bootstrap(
                    client,
                    &terminal_id,
                    [round * 10 + n, 1],
                    [80, 24],
                    says.as_bytes(),
                );
            }
            Command::DetachResource { .. } => {
                let result = CommandResult::Ok;
                client
                    .feed(FrameKind::CommandResult { request_id, result })
                    .unwrap();
            }
            _ => {}
        }
    }
}

fn settle(rt: &mut rune::Runtime<Desk>, client: &Client, round: u64, listed: &SessionSnapshot) {
    for _ in 0..4 {
        serve(client, round, listed);
        poll_at(rt, 1.0);
    }
}

/// The terminal in front, once it shows a frame and nothing says it failed.
fn opened(rt: &rune::Runtime<Desk>, client: &Client) -> Option<ResourceId> {
    let shown = rt.state.connection.shown.as_ref()?;
    let framed = client.view_generation(shown.view?).unwrap_or(0) > 0;
    (framed && !rt.state.opening_stalled(Some(&shown.resource))).then(|| shown.resource.clone())
}

#[test]
fn ending_a_session_opens_the_terminals_of_one_visited_before() {
    let client = Arc::new(Runtime::embedded(ControlOptions {
        session_recovery: SessionRecovery::CallerValidated,
        ..ControlOptions::default()
    }));
    let mut desk = crate::test_support::window();
    desk.link.heard = true;
    desk.connection.client = Some(Arc::clone(&client));
    let mut rt = crate::test_support::app(desk, (1100.0, 720.0), 1.0);
    client.with_control(ControlPlane::connection_opened);
    let _ = client.take_outbound();
    client.feed(crate::wire_fixture::hello(1, false)).unwrap();
    let both = inventory(&[(1, "work", &[1]), (2, "other", &[2, 3])]);
    settle(&mut rt, &client, 1, &both);

    rt.update(|desk, _| desk.show(&id(2), "other"));
    settle(&mut rt, &client, 2, &both);
    assert_eq!(opened(&rt, &client), Some(id(2)));
    rt.update(|desk, _| desk.show(&id(1), "work"));
    settle(&mut rt, &client, 3, &both);
    assert_eq!(opened(&rt, &client), Some(id(1)));

    // End `work`: its terminal closes and the inventory no longer lists it.
    let other = inventory(&[(2, "other", &[2, 3])]);
    client
        .feed(phux_wire_fixtures::closed(&id(1), Some(0)))
        .unwrap();
    client.with_control(ControlPlane::refresh_topology);
    settle(&mut rt, &client, 4, &other);
    let landed = opened(&rt, &client);
    assert!(
        matches!(landed, Some(ref id) if [2, 3].contains(&id.local_id().unwrap())),
        "lands on a live terminal of `other`: {landed:?}"
    );
}
