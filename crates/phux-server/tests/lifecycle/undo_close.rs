//! Undo Close (`HOLD_CLOSE`, `REOPEN_CLOSED`): a held pane keeps its process
//! through the grace and past it once reopened; one left alone is closed
//! for real when the grace ends.

use std::time::Duration;

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{
    AgentEvent, Command, CommandResult, CommandValue, ResourceLifecycle, SpawnResource,
};
use phux_protocol::wire::info::SessionSnapshot;
use phux_server_testkit::{Spawn, command};

use crate::common::{
    Seen, Server, create_seeded, find, next_event, session, sh, spawned, state, subscribe,
    wait_for_state,
};

fn lists(snapshot: &SessionSnapshot, pane: &ResourceId) -> bool {
    snapshot.resources.iter().any(|r| &r.id == pane)
}

fn hold(pane: &ResourceId, grace_ms: u32) -> Command {
    Command::HoldClose {
        ids: vec![pane.clone()],
        grace_ms,
        end_session: false,
    }
}

#[test]
fn a_reopened_pane_outlives_its_grace_with_the_same_process() {
    phux_server_testkit::run_local(async {
        let server = Server::pty(Some("anchor"));
        let mut conn = server.connect().await;
        let pane = create_seeded(&mut conn, 1, "work", true).await;

        let held = command(&mut conn, 2, hold(&pane, 300)).await;
        assert!(matches!(held, CommandResult::Ok), "{held:?}");
        assert!(
            lists(&state(&mut conn, 3).await, &pane),
            "held, still running"
        );
        let reopened = command(&mut conn, 4, Command::ReopenClosed { ids: vec![] }).await;
        assert_eq!(
            reopened,
            CommandResult::OkWith(CommandValue::ResourceId(pane.clone()))
        );

        tokio::time::sleep(Duration::from_millis(700)).await;
        assert!(
            lists(&state(&mut conn, 5).await, &pane),
            "reopened, never closed"
        );
        drop(conn);
        server.stop().await;
    });
}

#[test]
fn a_held_pane_is_freed_when_its_grace_ends() {
    phux_server_testkit::run_local(async {
        let server = Server::pty(Some("anchor"));
        let mut conn = server.connect().await;
        let pane = create_seeded(&mut conn, 1, "work", true).await;

        let held = command(&mut conn, 2, hold(&pane, 200)).await;
        assert!(matches!(held, CommandResult::Ok), "{held:?}");
        wait_for_state(&mut conn, 10, "the held pane to close", |s| {
            !lists(s, &pane)
        })
        .await;
        let reopened = command(&mut conn, 3, Command::ReopenClosed { ids: vec![] }).await;
        assert!(
            matches!(reopened, CommandResult::Error { .. }),
            "{reopened:?}"
        );
        drop(conn);
        server.stop().await;
    });
}

fn close_session(pane: &ResourceId, grace_ms: u32) -> Command {
    Command::HoldClose {
        ids: vec![pane.clone()],
        grace_ms,
        end_session: true,
    }
}

/// A finished pane kept for its result is not in what a client lists, so the
/// close doesn't name it. The session ends all the same, by the connection
/// that closed it, which has gone.
#[test]
fn a_held_session_is_deleted_when_its_grace_ends() {
    phux_server_testkit::run_local(async {
        let server = Server::pty(Some("anchor"));
        let mut conn = server.connect().await;
        let mut events = server.connect().await;
        subscribe(&mut events, 1, None, Some(u64::MAX)).await;
        let pane = create_seeded(&mut conn, 1, "work", true).await;
        let finished = Spawn {
            owner_terminal: Some(pane.clone()),
            resource: Some(Box::new(
                SpawnResource::default().with_retain_secs(Some(600)),
            )),
            ..sh("exit 3")
        };
        let finished = spawned(&mut conn, 2, finished).await;
        wait_for_state(&mut conn, 10, "it to exit", |s| {
            find(s, &finished).is_some_and(|r| matches!(r.lifecycle, ResourceLifecycle::Exited))
        })
        .await;

        let mut desk = server.connect().await;
        let held = command(&mut desk, 3, close_session(&pane, 200)).await;
        assert!(matches!(held, CommandResult::Ok), "{held:?}");
        drop(desk);
        let closed = next_event(&mut events, |e: &Seen| {
            e.terminal.as_ref() == Some(&pane)
                && matches!(e.event, AgentEvent::ResourceClosed { .. })
        })
        .await;
        assert!(closed.stamp.is_some_and(|stamp| stamp.actor.is_some()));
        wait_for_state(&mut conn, 100, "the held session to go", |s| {
            session(s, "work").is_none()
        })
        .await;
        drop((conn, events));
        server.stop().await;
    });
}

/// A pane someone opened during the wait is not what was closed: it runs on
/// in its session, and only the closed ones end.
#[test]
fn a_pane_opened_during_the_wait_outlives_a_held_session() {
    phux_server_testkit::run_local(async {
        let server = Server::pty(Some("anchor"));
        let mut conn = server.connect().await;
        let pane = create_seeded(&mut conn, 1, "work", true).await;
        let held = command(&mut conn, 2, close_session(&pane, 700)).await;
        assert!(matches!(held, CommandResult::Ok), "{held:?}");
        let opened = Spawn {
            owner_terminal: Some(pane.clone()),
            ..sh("read _")
        };
        let opened = spawned(&mut conn, 3, opened).await;
        let after = wait_for_state(&mut conn, 10, "the held pane to close", |s| {
            !lists(s, &pane)
        })
        .await;
        assert!(lists(&after, &opened), "the new pane runs on");
        assert!(session(&after, "work").is_some(), "in its session");
        drop(conn);
        server.stop().await;
    });
}
