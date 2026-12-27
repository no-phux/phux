//! The agent-stats plugin against a real server: its hooks count an agent's
//! finished task and working time into `phux.agent-stats/v1`, and forget
//! the pane when it exits.

use crate::common;

use std::path::Path;
use std::time::Duration;

use serde_json::Value;
use tempfile::TempDir;

use crate::hermetic::{phux_with, prepare_dirs, start_server};

const DEADLINE: Duration = Duration::from_secs(30);
const ID: &str = "com.phux.agent-stats";

fn phux(dir: &Path, args: &[&str]) -> common::Out {
    phux_with(
        dir,
        args,
        b"",
        &[
            ("XDG_DATA_HOME", dir.join("data").to_str().unwrap()),
            ("PHUX_BIN", crate::runner::phux_bin()),
        ],
    )
    .into()
}

fn stored(socket: &Path) -> Option<Value> {
    let runtime = crate::common::runtime();
    let bytes = runtime.block_on(async {
        let mut conn = phux_client::attach::connection::Connection::connect(socket)
            .await
            .ok()?;
        phux_client::global_metadata::read(&mut conn, &["phux.agent-stats/v1"])
            .await
            .ok()?
            .pop()
            .flatten()
    })?;
    Some(serde_json::from_slice(&bytes).expect("JSON"))
}

/// Poll until `ready` holds, panicking with `what` at the deadline.
fn until<T>(what: &str, ready: impl FnMut() -> Option<T>) -> T {
    common::until(DEADLINE, ready).unwrap_or_else(|| panic!("never: {what}"))
}

fn set_builtin(dir: &Path, enabled: bool) {
    std::fs::write(
        dir.join("config/phux/config.toml"),
        format!("[builtin-plugins]\nagent-stats = {enabled}\n"),
    )
    .unwrap();
}

fn start(dir: &Path) -> crate::hermetic::Server {
    start_server(
        dir,
        &[],
        &[
            ("PHUX_BIN", crate::runner::phux_bin()),
            ("XDG_DATA_HOME", dir.join("data").to_str().unwrap()),
        ],
    )
}

fn create_pane(dir: &Path, sock: &str, session: &str) -> String {
    let created: Value = until("a pane", || {
        let out = phux(
            dir,
            &[
                "--socket", sock, "new", "--json", "-s", session, "--", "/bin/sh", "-c", "sleep 60",
            ],
        );
        out.success().then(|| out.json())
    });
    created["terminal_id"]
        .as_u64()
        .expect("terminal id")
        .to_string()
}

fn set_state(dir: &Path, sock: &str, pane: &str, state: &str) {
    phux(
        dir,
        &[
            "--socket", sock, "agent", "set", "--name", "fox", "--kind", "claude", "--state",
            state, pane,
        ],
    )
    .ok();
}

#[test]
#[ignore = "spawns a real server; runs in the e2e lane"]
fn plugin_hooks_count_work_and_prune_exited_panes() {
    let dir = TempDir::new().expect("tempdir");
    prepare_dirs(dir.path());
    set_builtin(dir.path(), true);
    let _server = start(dir.path());
    let socket = dir.path().join("phux2.sock");
    let sock = socket.to_str().expect("utf-8 path");
    let id = create_pane(dir.path(), sock, "a");
    let pane = format!("@{id}");
    set_state(dir.path(), sock, &pane, "working");
    until("the plugin recording work", || {
        stored(&socket).filter(|doc| doc["agents"].get(&id).is_some())
    });
    std::thread::sleep(Duration::from_millis(1100));
    set_state(dir.path(), sock, &pane, "done");
    let doc = until("the finished task", || {
        stored(&socket).filter(|doc| doc["agents"][&id]["turns"] == 1)
    });
    assert_eq!(doc["v"], 1, "{doc}");
    let agent = &doc["agents"][&id];
    assert_eq!(
        (agent["kind"].as_str(), agent["name"].as_str()),
        (Some("claude"), Some("fox"))
    );
    assert!(agent["working_s"].as_i64().unwrap() >= 1, "{doc}");
    assert!(agent["first_seen_ms"].as_i64().unwrap() <= agent["updated_ms"].as_i64().unwrap());

    assert_eq!(
        phux(dir.path(), &["--socket", sock, "agent", "stats"]).json(),
        doc
    );
    phux(dir.path(), &["--socket", sock, "kill", "--yes", &pane]).ok();

    until("the exited pane is forgotten", || {
        stored(&socket).filter(|doc| doc["agents"].get(&id).is_none())
    });
}

#[test]
#[ignore = "spawns real servers; runs in the e2e lane"]
fn switching_off_bundled_agent_stats_removes_the_collector() {
    let dir = TempDir::new().expect("tempdir");
    prepare_dirs(dir.path());
    phux(dir.path(), &["plugin", "enable", "agent-stats"]).ok();
    let listed = phux(dir.path(), &["plugin", "list", "--json"]).json();
    assert_eq!(listed["plugins"][0]["id"], ID);
    let show = phux(dir.path(), &["config", "run", ID, "show"]).json();
    assert_eq!(show, serde_json::json!({"agents": {}, "v": 1}));

    set_builtin(dir.path(), false);
    let _server = start(dir.path());
    let socket = dir.path().join("phux2.sock");
    let sock = socket.to_str().unwrap();
    let id = create_pane(dir.path(), sock, "a");
    let pane = format!("@{id}");
    set_state(dir.path(), sock, &pane, "working");
    set_state(dir.path(), sock, &pane, "done");

    let listed = phux(dir.path(), &["plugin", "list", "--json"]).json();
    assert_eq!(listed["plugins"], serde_json::json!([]));
    assert!(!phux(dir.path(), &["config", "run", ID, "show"]).success());
    assert!(stored(&socket).is_none());
}

// Plugin commands queue a reload. Wait for this one, not an earlier success.
fn toggle(dir: &Path, sock: &str, action: &str, previous: u64) -> u64 {
    phux(dir, &["--socket", sock, "plugin", action, "agent-stats"]).ok();
    until("server reconciled plugin change", || {
        let report = phux(dir, &["--socket", sock, "plugin", "inspect", "--json"]).json();
        let server = &report["health"]["server"]["value"];
        let applied = server["reconciled"].as_u64()?;
        (server["reload"] == "reconciled" && applied > previous).then_some(applied)
    })
}

#[test]
#[ignore = "spawns a real server; runs in the e2e lane"]
fn enabling_agent_stats_installs_hooks_on_the_running_server() {
    let dir = TempDir::new().expect("tempdir");
    let dir = dir.path();
    prepare_dirs(dir);
    let _server = start(dir);
    let socket = dir.join("phux2.sock");
    let sock = socket.to_str().unwrap();
    let id = create_pane(dir, sock, "first");
    assert!(stored(&socket).is_none());

    let enabled = toggle(dir, sock, "enable", 0);
    set_state(dir, sock, &format!("@{id}"), "working");
    until("the newly enabled hook recording work", || {
        stored(&socket).filter(|doc| doc["agents"][&id]["name"] == "fox")
    });

    let disabled = toggle(dir, sock, "disable", enabled);
    let skipped = create_pane(dir, sock, "disabled");
    set_state(dir, sock, &format!("@{skipped}"), "working");

    // Observe a later write before asserting that the disabled event was skipped.
    toggle(dir, sock, "enable", disabled);
    let resumed = create_pane(dir, sock, "resumed");
    set_state(dir, sock, &format!("@{resumed}"), "working");
    let doc = until("the re-enabled hook recording work", || {
        stored(&socket).filter(|doc| doc["agents"][&resumed]["name"] == "fox")
    });
    assert_eq!(doc["agents"][&id]["name"], "fox", "{doc}");
    assert!(doc["agents"].get(&skipped).is_none(), "{doc}");
}
