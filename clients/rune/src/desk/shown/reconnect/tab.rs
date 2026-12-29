//! A server upgraded in place comes back as a new incarnation with the same
//! tabs. The window stays on the tab the person had open, found by its key,
//! not the server's first (phux-ed8lq).

use std::sync::Arc;

use phux_client_runtime::Runtime;
use phux_client_runtime::control::{ControlOptions, ControlPlane, SessionRecovery};
use phux_protocol::ids::{
    AuthorityId, ResourceId, ResourceKey, Revision, SessionId, SessionKey, WindowId,
};
use phux_protocol::wire::frame::{
    Command, CommandResult, CommandValue, FrameKind, OrganizationPage, ResourceRecord,
    SessionRecord,
};
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};

use super::{attached, bootstrap, sent_without_typing};
use crate::desk::Desk;
use crate::test_support::drive::poll_at;
use crate::wire_fixture::{answer, organization, request};

/// The two tabs' terminal ids on incarnation `server`. Only the keys are
/// promised to survive, so the upgraded server numbers them differently.
fn ids(server: u8) -> [ResourceId; 2] {
    let base = if server == 1 { 1 } else { 3 };
    [ResourceId::local(base), ResourceId::local(base + 1)]
}

fn tab_key(n: u8) -> ResourceKey {
    ResourceKey::new([n; 16]).expect("key")
}

/// One session with two tabs; the server's own active tab is the first.
fn inventory(server: u8) -> SessionSnapshot {
    let work = SessionId::new(1);
    let [one, two] = ids(server);
    let (first, second) = (WindowId::new(1), WindowId::new(2));
    let tab = |id, name: &str, active: &ResourceId| {
        WindowInfo::new(id, work, name).with_active_resource(Some(active.clone()))
    };
    let terminal = |id: &ResourceId, window| {
        ResourceInfo::new(id.clone(), window, 80, 24).with_session(Some(work))
    };
    SessionSnapshot::new(work, first, one.clone())
        .with_sessions(vec![
            SessionInfo::new(work, "work").with_key(Some(SessionKey::new([9; 16]).expect("key"))),
        ])
        .with_windows(vec![tab(first, "first", &one), tab(second, "second", &two)])
        .with_resources(vec![terminal(&one, first), terminal(&two, second)])
}

fn records(server: u8) -> OrganizationPage {
    let session = SessionKey::new([9; 16]).expect("key");
    let rev = Revision::new(u64::from(server));
    OrganizationPage::new(AuthorityId::new([7; 16]).expect("authority"), rev, 0)
        .with_sessions(vec![
            SessionRecord::new(session, "work", rev)
                .with_live(Some(SessionId::new(1)))
                .with_members(2),
        ])
        .with_resources(
            ids(server)
                .into_iter()
                .zip([1, 2])
                .map(|(id, n)| ResourceRecord::new(tab_key(n), session, rev).with_live(Some(id)))
                .collect(),
        )
}

/// Incarnation `server` answers a new connection: inventory and records.
fn greet_as(client: &phux_client_runtime::Client, server: u8) {
    client
        .feed(crate::wire_fixture::hello(server, true))
        .expect("hello");
    let sent = sent_without_typing(client);
    if let Some(state) = request(&sent, |c| matches!(c, Command::GetState { .. })) {
        answer(client, state, CommandValue::State(inventory(server)));
    } else {
        // The same incarnation re-attached the session: `stream` answers.
        let attach_id = crate::wire_fixture::attach_id(&sent).expect("an inventory or an attach");
        super::HELD_ATTACH.with(|held| held.set(Some(attach_id)));
    }
    organization(client, &sent, records(server));
}

/// The server streams what the window asked for: a session attach brings
/// both tabs, a single subscription brings `terminal`.
fn stream(client: &phux_client_runtime::Client, server: u8, terminal: &ResourceId, round: u64) {
    let frames = sent_without_typing(client);
    let held = super::HELD_ATTACH.with(std::cell::Cell::take);
    if let Some(attach_id) = held.or_else(|| crate::wire_fixture::attach_id(&frames)) {
        attached(client, attach_id, inventory(server));
        for id in ids(server) {
            bootstrap(client, &id, [round; 2], [80, 24], b"x");
        }
        client
            .feed(FrameKind::AttachReady { attach_id })
            .expect("attach ready");
        return;
    }
    let Some(request_id) = frames.iter().find_map(|frame| match frame {
        FrameKind::Command {
            request_id,
            command: Command::AttachResource { terminal_id, .. },
        } if terminal_id == terminal => Some(*request_id),
        _ => None,
    }) else {
        return;
    };
    client
        .feed(FrameKind::CommandResult {
            request_id,
            result: CommandResult::Ok,
        })
        .expect("the subscription");
    bootstrap(client, terminal, [round; 2], [80, 24], b"x");
}

fn shown(rt: &rune::Runtime<Desk>) -> Option<ResourceId> {
    let desk = &rt.state;
    desk.connection
        .wanted
        .as_ref()
        .map(|(id, _)| id.clone())
        .or_else(|| {
            desk.connection
                .shown
                .as_ref()
                .map(|shown| shown.resource.clone())
        })
}

#[test]
fn a_server_upgraded_in_place_keeps_the_open_tab() {
    for server in [1, 2] {
        let client = Arc::new(Runtime::embedded(ControlOptions {
            session_recovery: SessionRecovery::CallerValidated,
            ..ControlOptions::default()
        }));
        let mut desk = crate::test_support::window();
        desk.link.heard = true;
        desk.connection.client = Some(Arc::clone(&client));
        let env = rune::Env::new(true, 2.0);
        let mut rt = crate::test_support::runtime(desk, crate::ui::view, (1100.0, 720.0), env);
        client.with_control(ControlPlane::connection_opened);
        greet_as(&client, 1);
        poll_at(&mut rt, 1.0);
        let [one, two] = ids(1);
        rt.update(|desk, _| desk.show(&one, "work"));
        poll_at(&mut rt, 1.0);
        stream(&client, 1, &one, 1);
        poll_at(&mut rt, 1.0);
        rt.update(|desk, _| desk.show(&two, "work"));
        poll_at(&mut rt, 1.0);
        stream(&client, 1, &two, 2);
        poll_at(&mut rt, 1.0);
        assert_eq!(shown(&rt), Some(two), "the second tab is open");

        // The server re-execs: the socket drops, and the same client dials
        // the new process.
        client.with_control(|control| control.connection_lost(None));
        poll_at(&mut rt, 1.0);
        client.with_control(ControlPlane::connection_opened);
        greet_as(&client, server);
        let second = ids(server)[1].clone();
        for round in 3..6 {
            poll_at(&mut rt, 1.0);
            stream(&client, server, &second, round);
        }
        poll_at(&mut rt, 1.0);
        assert_eq!(
            shown(&rt),
            Some(second),
            "incarnation {server}: still on the second tab"
        );
    }
}
