//! `GET_SCREEN` with `GET_SCREEN_SINCE_AGENT` (`phux snapshot --since-agent`):
//! what a pane printed before its agent registered stays out, on screen and
//! once it scrolls into history.

use std::time::Duration;

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{
    Command, CommandResult, CommandValue, ErrorCode, GET_SCREEN_SINCE_AGENT, RESOURCE_AGENT_KEY,
    Scope,
};
use phux_server_testkit::{command, send_frame};
use tokio::net::UnixStream;

use crate::common::{Server, create};

/// Prints a marker, then waits; on release prints the agent's line, and on a
/// second release enough rows to scroll both into history.
const SCRIPT: &str = "echo BEFORE_AGENT; read _; echo SINCE_AGENT; read _; \
                      i=0; while [ $i -lt 60 ]; do echo row$i; i=$((i+1)); done; read _";

async fn screen(probe: &mut UnixStream, pane: &ResourceId, format: u8) -> CommandResult {
    command(
        probe,
        7,
        Command::GetScreen {
            terminal_id: pane.clone(),
            request_scrollback: Some(0),
            cells: false,
            format,
        },
    )
    .await
}

fn text(result: &CommandResult) -> &str {
    match result {
        CommandResult::OkWith(CommandValue::Json(json)) => json,
        other => panic!("expected a screen, got {other:?}"),
    }
}

/// Press Enter in the pane.
async fn enter(probe: &mut UnixStream, pane: &ResourceId) {
    let key = phux_protocol::input::InputEvent::Key(phux_server_testkit::enter_key());
    let routed = command(
        probe,
        8,
        phux_server_testkit::route_input(pane.clone(), key),
    )
    .await;
    assert_eq!(routed, CommandResult::Ok);
}

/// Poll the full read until it shows `needle`.
async fn printed(probe: &mut UnixStream, pane: &ResourceId, needle: &str) {
    for _ in 0..200 {
        if text(&screen(probe, pane, 0).await).contains(needle) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("{needle} never printed");
}

/// Poll the since-agent read until the record written on the other
/// connection has landed (`NOT_FOUND` until then) and the pane has marked
/// the agent's start (`UNAVAILABLE` until then).
async fn marked(probe: &mut UnixStream, pane: &ResourceId) -> String {
    for _ in 0..200 {
        match screen(probe, pane, GET_SCREEN_SINCE_AGENT).await {
            CommandResult::Error {
                code: ErrorCode::NotFound | ErrorCode::Unavailable,
                ..
            } => tokio::time::sleep(Duration::from_millis(25)).await,
            other => return text(&other).to_owned(),
        }
    }
    panic!("the agent's start was never marked");
}

#[test]
fn since_agent_leaves_out_what_the_pane_printed_before_the_agent() {
    phux_server_testkit::run_local(async {
        let server = Server::pty(Some("anchor"));
        let mut writer = server.connect().await;
        let mut probe = server.connect().await;
        let created = create(
            &mut writer,
            1,
            serde_json::json!({ "name": "work", "command": ["/bin/sh", "-c", SCRIPT] }),
        )
        .await;
        let pane =
            ResourceId::local(u32::try_from(created["terminal_id"].as_u64().unwrap()).unwrap());
        printed(&mut probe, &pane, "BEFORE_AGENT").await;

        let refused = screen(&mut probe, &pane, GET_SCREEN_SINCE_AGENT).await;
        assert!(
            matches!(
                refused,
                CommandResult::Error {
                    code: ErrorCode::NotFound,
                    ..
                }
            ),
            "no agent, no read: {refused:?}"
        );

        let record = br#"{"name":"claude","kind":"claude","state":"working"}"#.to_vec();
        let set = phux_server_testkit::set_metadata(
            2,
            Scope::Resource(pane.clone()),
            RESOURCE_AGENT_KEY,
            record,
        );
        send_frame(&mut writer, &set).await;
        let on_screen = marked(&mut probe, &pane).await;
        assert!(!on_screen.contains("BEFORE_AGENT"), "{on_screen}");

        enter(&mut probe, &pane).await;
        printed(&mut probe, &pane, "SINCE_AGENT").await;
        let on_screen = text(&screen(&mut probe, &pane, GET_SCREEN_SINCE_AGENT).await).to_owned();
        assert!(on_screen.contains("SINCE_AGENT"), "{on_screen}");
        assert!(!on_screen.contains("BEFORE_AGENT"), "{on_screen}");

        enter(&mut probe, &pane).await;
        printed(&mut probe, &pane, "row59").await;
        let full = text(&screen(&mut probe, &pane, 0).await).to_owned();
        assert!(
            full.contains("BEFORE_AGENT"),
            "plain scrollback keeps it: {full}"
        );
        let since = text(&screen(&mut probe, &pane, GET_SCREEN_SINCE_AGENT).await).to_owned();
        assert!(
            since.contains("SINCE_AGENT") && since.contains("row59"),
            "{since}"
        );
        assert!(
            !since.contains("BEFORE_AGENT"),
            "scrolled into history: {since}"
        );

        drop((writer, probe));
        server.stop().await;
    });
}
