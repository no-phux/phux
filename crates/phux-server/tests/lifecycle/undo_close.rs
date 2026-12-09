//! Undo Close (`HOLD_CLOSE`, `REOPEN_CLOSED`): a held pane keeps its process
//! through the grace and past it once reopened; one left alone is closed
//! for real when the grace ends.

use std::time::Duration;

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue};
use phux_protocol::wire::info::SessionSnapshot;
use phux_server_testkit::command;

use crate::common::{Server, create_seeded, state, wait_for_state};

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

#[test]
fn a_held_session_is_deleted_when_its_grace_ends() {
    phux_server_testkit::run_local(async {
        let server = Server::pty(Some("anchor"));
        let mut conn = server.connect().await;
        let pane = create_seeded(&mut conn, 1, "work", true).await;

        let close = Command::HoldClose {
            ids: vec![pane.clone()],
            grace_ms: 200,
            end_session: true,
        };
        assert!(matches!(
            command(&mut conn, 2, close).await,
            CommandResult::Ok
        ));
        wait_for_state(&mut conn, 10, "the held session to go", |s| {
            crate::common::session(s, "work").is_none()
        })
        .await;
        drop(conn);
        server.stop().await;
    });
}
