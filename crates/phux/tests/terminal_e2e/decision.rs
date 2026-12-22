//! The interactive and JSON callers share one disposable work store.
use crate::common::{Out, PtyAttach, ServerGuard};
use serde_json::{Value, json};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(20);

fn window(server: &ServerGuard) -> PtyAttach {
    PtyAttach::start_client(
        "decision",
        &["--socket", &server.socket_text()],
        (110, 25),
        |_, cmd| {
            for (key, path) in server.isolated_home().env() {
                cmd.env(key, path);
            }
            cmd.env("PHUX_AGENT_ADDRESS", "reviewer");
        },
    )
}

fn put(server: &ServerGuard, generation: u64, expected: Option<u64>) -> Value {
    let params = json!({
        "source":"build:preview","source_revision":generation,"expected_revision":expected,
        "title":format!("Build proposal {generation}"),"urgency":200,
        "payload":{"kind":"preview","before":"blue","after":"green"},
        "provenance":{"host":"local","pane":"@1","harness":"fixture"}
    });
    Out::of(
        server
            .cmd(&["decision", "put", &params.to_string(), "--json"])
            .env("PHUX_AGENT_ADDRESS", "producer"),
    )
    .json()
}

#[test]
#[ignore = "isolated server, keeper and PTY; run in the e2e lane"]
fn decision_steer_requeue_defer_undo_approve() {
    let server = ServerGuard::builder("triage").isolated_home().start();
    let first = put(&server, 1, None);
    let params = json!({"id":first["item"]["id"]}).to_string();
    let get = || server.json(&["decision", "get", &params, "--json"])["item"].clone();
    let mut ui = window(&server);
    ui.await_painted(&["Build proposal 1", "a Approve"], WAIT);
    ui.send(b"\r");
    ui.await_painted(&["Esc list", "Before  blue", "After   green"], WAIT);
    // The producer's @1 is untrusted display text, even on a local host.
    ui.send(b"p");
    ui.await_painted(&["No live local pane"], WAIT);
    ui.send(b" \x1b[200~try teal\x1b[201~\r");
    ui.await_painted(&["In progress 1", "Inbox Zero"], WAIT);
    assert_eq!(get()["value"], "try teal");
    put(&server, 2, Some(2));
    ui.await_painted(&["Build proposal 2"], WAIT);
    ui.send(b"d");
    ui.await_painted(&["z Undo last"], WAIT);
    assert_eq!(get()["state"], "deferred");
    ui.send(b"z");
    ui.await_painted(&["Build proposal 2  r5"], WAIT);
    ui.send(b"a");
    ui.await_painted(&["Closed 1"], WAIT);
    assert!(crate::common::eventually(WAIT, || get()["state"] == "resolved"));
    ui.send(b"q");
    assert!(ui.wait_exit(WAIT).success());
    assert!(ui.terminal_is_cooked());
}

#[test]
#[ignore = "isolated live server, keeper and PTY; run in the e2e lane"]
fn decision_drills_into_only_the_declared_pane_and_returns() {
    let server = ServerGuard::builder("drill")
        .isolated_home()
        .env("SHELL", "/bin/sh")
        .seed_command("echo LIVE_PANE; exec /bin/sh")
        .start();
    server.success(&[
        "agent", "set", "work", "--name", "worker", "--kind", "shell", "--state", "blocked",
    ]);
    let mut ui = window(&server);
    ui.await_painted(&["Waiting for input"], WAIT);
    ui.send(b"p");
    ui.await_painted(&["LIVE_PANE"], WAIT);
    ui.send(b"\x1d");
    assert!(crate::common::eventually(WAIT, || {
        ui.painted()
            .rsplit_once("LIVE_PANE")
            .is_some_and(|(_, after)| after.contains("Needs you"))
    }));
    ui.send(b"q");
    assert!(ui.wait_exit(WAIT).success());
    assert!(ui.terminal_is_cooked());
}
