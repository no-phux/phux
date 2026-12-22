use std::sync::Arc;

use phux_client_core::org_ops::OrgOutcome;
use phux_client_runtime::Client;
use phux_client_runtime::control::{ControlOptions, Status, Topology};
use phux_protocol::caps::ServerFeatureExt;
use phux_protocol::ids::{AuthorityId, Revision, SessionId, WindowId};
use phux_protocol::wire::frame::{
    AttachTarget, Command, CommandResult, CommandValue, Committed, FrameKind, LaunchSpec,
    OrganizationPage, SessionLifetime, SessionRecord,
};
use phux_protocol::wire::info::{SessionInfo, SessionSnapshot};

use super::leave::Exit;
use super::*;
use crate::wire_fixture::outbound as sent;

mod cover;
mod down;
mod exits;
mod machine;
mod owned;
mod reaped;
mod trip;
mod unanswered;

pub(super) fn key(n: u8) -> SessionKey {
    let Some(key) = SessionKey::new([n; 16]) else {
        panic!("a nonzero key")
    };
    key
}

/// The sessions every fixture server lists: `work` is selected, and `tui`
/// is a bare window's session only when a test says so.
const SESSIONS: [(u32, &str); 3] = [(1, "work"), (2, "tui"), (3, "other")];

/// A real browsing connection with `SESSION_KILL`, three keyed sessions (`n`
/// has key `[n; 16]`) and a seeded organization journal. No process or
/// socket. The window's own topology lists what the server does, one pane a
/// session (`n` holds pane `n`), and shows `work`'s.
pub(super) fn fixture() -> (Arc<Client>, Desk) {
    let features = [
        ServerFeatureExt::Organization,
        ServerFeatureExt::SessionKill,
    ];
    let (client, asked) = crate::wire_fixture::greeted(
        ControlOptions::default(),
        crate::wire_fixture::caps(&features),
    );
    let info = SESSIONS.map(|(id, name)| SessionInfo::new(SessionId::new(id), name));
    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(0))
        .with_sessions(info.to_vec());
    let Some(authority) = AuthorityId::new([1; 16]) else {
        panic!("a nonzero authority")
    };
    let records = SESSIONS.map(|(id, name)| {
        SessionRecord::new(key(num(id)), name, Revision::new(1)).with_live(Some(SessionId::new(id)))
    });
    let page =
        OrganizationPage::new(authority, Revision::new(1), 0).with_sessions(records.to_vec());
    for frame in asked {
        let FrameKind::Command {
            request_id,
            command,
        } = frame
        else {
            continue;
        };
        let result = match command {
            Command::GetState { .. } => {
                CommandResult::OkWith(CommandValue::State(snapshot.clone()))
            }
            Command::GetOrganization { .. } => {
                CommandResult::OkWith(CommandValue::OrganizationPage(Box::new(page.clone())))
            }
            _ => continue,
        };
        let fed = client.feed(FrameKind::CommandResult { request_id, result });
        assert!(fed.is_ok(), "the fixture's answer is taken");
    }
    client.attach_session(AttachTarget::ByName("work".into()));
    assert_eq!(client.selected_session(), Some(1));
    let mut desk = crate::test_support::window();
    desk.connection.client = Some(client.clone());
    desk.connection.status = Status::Attached;
    let mut topology = Topology::from_snapshot(&snapshot);
    for session in &mut topology.sessions {
        session.key = Some(key(num(session.id)));
        session.lifetime = Some(SessionLifetime::Persistent);
    }
    topology.panes = (SESSIONS.iter())
        .map(|(id, name)| crate::test_support::server::bare_pane(*id, *id, name))
        .collect();
    desk.connection.topology = Some(topology);
    // The window observed this server's HELLO: selection is scoped to it.
    desk.connection.seed_view_sources(&[1; 16], &[]);
    show(&mut desk, 1);
    let _ = sent(&client);
    (client, desk)
}

fn num(id: u32) -> u8 {
    u8::try_from(id).unwrap_or(u8::MAX)
}

/// Put pane `n` on screen.
pub(super) fn show(desk: &mut Desk, n: u32) {
    desk.connection.shown = Some(crate::desk::Shown {
        resource: ResourceId::local(n),
        view: None,
    });
}

/// The topology no longer lists session `id`, nor its pane.
pub(super) fn end_session(desk: &mut Desk, id: u32) {
    if let Some(topology) = &mut desk.connection.topology {
        topology.sessions.retain(|session| session.id != id);
        topology.panes.retain(|pane| pane.session_id != id);
    }
    if desk.shown_resource() == Some(&ResourceId::local(id)) {
        desk.connection.shown = None;
    }
}

/// [`fixture`] in the terminal UI: `tui` is the bare window's session, made
/// from `work`'s pane, selected and on screen.
pub(super) fn inside() -> (Arc<Client>, Desk) {
    let (client, mut desk) = fixture();
    client.attach_session(AttachTarget::ByName("tui".into()));
    assert_eq!(client.selected_session(), Some(2));
    show(&mut desk, 2);
    desk.bare = Some(Bare {
        session: "tui".to_owned(),
        key: Some(key(2)),
        origin: Origin {
            name: "work".to_owned(),
            key: Some(key(1)),
            pane: Some(ResourceId::local(1)),
        },
        state: State::Shown,
        since: 0.0,
        operation: None,
        epoch: desk.connection.view_epoch,
        pane: Some(ResourceId::local(2)),
    });
    let _ = sent(&client);
    (client, desk)
}

/// The sessions the window asked the host to end since last asked.
pub(super) fn killed(client: &Client) -> Vec<SessionKey> {
    sent(client)
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::Command {
                command: Command::SessionKill { session, .. },
                ..
            } => Some(session),
            _ => None,
        })
        .collect()
}

/// The sessions the window asked the host to make since last asked.
pub(super) fn created(client: &Client) -> Vec<(String, SessionLifetime, LaunchSpec)> {
    sent(client)
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::Command {
                command:
                    Command::SessionCreate {
                        name,
                        lifetime,
                        launch: Some(launch),
                        ..
                    },
                ..
            } => Some((name, lifetime, *launch)),
            _ => None,
        })
        .collect()
}

pub(super) fn state(desk: &Desk) -> Option<State> {
    desk.bare.as_ref().map(|bare| bare.state)
}

/// The create the window waits on commits as session `made`.
pub(super) fn commit(client: &Client, desk: &mut Desk, operation: OperationId, made: u8) -> bool {
    let receipt = Committed::new(operation, Revision::new(2)).with_session(Some(key(made)));
    desk.session_creation_outcome(client, operation, &OrgOutcome::Committed(Box::new(receipt)))
}

/// The topology lists the made session `made` as `tui-2`, id 4, pane 4.
pub(super) fn list_made(desk: &mut Desk, made: u8) {
    let Some(topology) = &mut desk.connection.topology else {
        return;
    };
    let mut session = crate::test_support::server::session(4, "tui-2", made);
    session.lifetime = Some(SessionLifetime::Ephemeral);
    topology.sessions.push(session);
    let pane = crate::test_support::server::bare_pane(4, 4, "tui-2");
    topology.panes.push(pane);
}

#[test]
fn the_script_runs_the_named_cli_with_the_session() {
    let dir = std::env::temp_dir().join(format!("phux-bare-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let fake = dir.join("phux");
    std::fs::write(&fake, "#!/bin/sh\necho \"$PHUX_ALLOW_NESTED $*\"\n").unwrap();
    std::process::Command::new("chmod")
        .args(["+x", fake.to_str().unwrap()])
        .status()
        .unwrap();
    let argv = command(fake.to_str(), "my session");
    let out = std::process::Command::new(&argv[0])
        .args(&argv[1..])
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "1 attach my session\n"
    );
}

#[test]
fn names_skip_sessions_that_exist() {
    use phux_client_runtime::control::SessionDescriptor;

    let session = |id, name: &str| SessionDescriptor {
        members: 1,
        ..crate::test_support::server::bare_session(id, name)
    };
    let topology = crate::desk::topology(vec![session(1, "tui"), session(2, "tui-2")], Vec::new());
    assert_eq!(unused_name(None, "tui"), "tui");
    assert_eq!(unused_name(Some(&topology), "tui"), "tui-3");
    assert_eq!(unused_name(Some(&topology), "work"), "work");
}
