//! Binary-level acceptance for attach roles: a real `phux server`
//! and real `phux attach` TUIs in pseudoterminals. `--viewer` watches and its
//! typing never reaches the pane; `--take` attaches holding the input lease
//! and its typing does. Each typed line is `echo NAME_$((6*7))`, so `NAME_42`
//! appears on the screen only if the pane's shell executed it; the echoed
//! command line alone never contains it.

use crate::common;

use std::path::Path;
use std::time::Duration;

use common::ServerGuard;
use phux_client::attach::connection::Connection;
use phux_protocol::wire::frame::{Command as WireCommand, CommandResult, CommandValue, StateScope};
use phux_protocol::wire::info::ResourceInfo;

const SESSION: &str = "work";
const DEADLINE: Duration = Duration::from_secs(20);
const SETTLE: Duration = Duration::from_secs(2);

fn screen(server: &ServerGuard) -> String {
    server.success(&["snapshot", SESSION])
}

fn pane(server: &ServerGuard) -> ResourceInfo {
    let runtime = crate::common::runtime();
    runtime.block_on(pane_state(&server.socket))
}

async fn pane_state(socket: &Path) -> ResourceInfo {
    let mut conn = tokio::time::timeout(DEADLINE, Connection::connect(socket))
        .await
        .expect("connect in time")
        .expect("HELLO");
    let result = tokio::time::timeout(
        DEADLINE,
        conn.request(
            1,
            WireCommand::GetState {
                scope: StateScope::Server,
            },
        ),
    )
    .await
    .expect("answered in time")
    .expect("request")
    .into_result_ignoring_interleaved();
    drop(conn);
    let CommandResult::OkWith(CommandValue::State(snapshot)) = result else {
        panic!("GET_STATE failed: {result:?}");
    };
    snapshot
        .resources
        .into_iter()
        .find(|info| info.kind.is_terminal())
        .expect("the seed pane is in the inventory")
}

fn wait_until(what: &str, done: impl FnMut() -> bool) {
    assert!(
        common::eventually(DEADLINE, done),
        "timed out waiting until {what}"
    );
}

#[test]
#[ignore = "spawns a real phux server and attached PTY clients; run via `just e2e`."]
fn attach_take_seizes_and_attach_viewer_cannot_type() {
    let server = ServerGuard::builder("roles")
        .env("SHELL", "/bin/sh")
        .start();

    let mut viewer =
        common::PtyAttach::start(&server.socket, &["--viewer", SESSION], (110, 30), &[]);
    wait_until("the viewer is listed", || !pane(&server).viewers.is_empty());
    assert_eq!(pane(&server).input_holder, None, "a viewer takes no lease");
    viewer.send(b"echo VIEWER_$((6*7))\r");
    std::thread::sleep(SETTLE);
    assert!(!screen(&server).contains("VIEWER_42"));

    let mut taker = common::PtyAttach::start(&server.socket, &["--take", SESSION], (110, 30), &[]);
    wait_until("the taker holds the lease", || {
        pane(&server).input_holder.is_some()
    });
    taker.send(b"echo TAKER_$((6*7))\r");
    wait_until("the taker's line runs", || {
        screen(&server).contains("TAKER_42")
    });
    assert!(!screen(&server).contains("VIEWER_42"));
    drop((viewer, taker));
}

/// `phux take --ttl` holds the pane after the command exits, and `phux give`
/// from the same principal (the owner socket) hands it back.
#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn take_with_a_ttl_holds_after_the_command_exits_until_give() {
    let server = ServerGuard::builder("take-ttl")
        .env("SHELL", "/bin/sh")
        .start();
    wait_until("the pane is listed", || {
        pane(&server).input_holder.is_none()
    });

    server.success(&["take", "--ttl", "600", SESSION]);
    assert!(
        pane(&server).input_holder.is_some(),
        "held after take exited"
    );
    server.success(&["give", SESSION]);
    assert_eq!(pane(&server).input_holder, None, "given back");
}
