//! Slot tabs end to end (`docs/organization.md#slot-tabs`): placement by a
//! hidden tab, and a stored tab strip before and after a cold restart.

use std::path::{Path, PathBuf};

use tempfile::TempDir;

use crate::hermetic::{NO_ENV, await_success, json_doc, phux, prepare_dirs, start_server, text};

fn store(dir: &Path) -> PathBuf {
    fn walk(at: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(at).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.to_string_lossy().ends_with("v1.sqlite3")
                && path.to_string_lossy().contains("/org/")
            {
                out.push(path);
            }
        }
    }
    let mut found = Vec::new();
    walk(&dir.join("state"), &mut found);
    found.pop().expect("an org store")
}

fn stored_arrangements(dir: &Path) -> Vec<serde_json::Value> {
    let db = rusqlite::Connection::open(store(dir)).expect("open the store");
    let mut rows = db
        .prepare("SELECT record FROM arrangements ORDER BY record")
        .unwrap();
    rows.query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|record| serde_json::from_str(&record.unwrap()).unwrap())
        .collect()
}

fn stored_slots(dir: &Path) -> Vec<(usize, u64)> {
    fn collect(node: &serde_json::Value, out: &mut Vec<(usize, u64)>) {
        if let Some(leaf) = node.get("leaf") {
            if let Some(tabs) = leaf["tabs"].as_array() {
                out.push((tabs.len(), leaf["shown_at"].as_u64().unwrap_or(0)));
            }
        } else if let Some(split) = node.get("split") {
            collect(&split["left"], out);
            collect(&split["right"], out);
        }
    }
    let mut slots = Vec::new();
    for arrangement in stored_arrangements(dir) {
        for group in arrangement["groups"].as_array().unwrap() {
            collect(&group["tree"], &mut slots);
        }
    }
    slots
}

fn on<'a>(socket: &'a str, args: &[&'a str]) -> Vec<&'a str> {
    [&["--socket", socket][..], args].concat()
}

fn terminal(dir: &Path, args: &[&str]) -> String {
    let id = json_doc(&await_success(dir, args, NO_ENV))["terminal_id"].clone();
    format!("@{id}")
}

fn spawn(dir: &Path, socket: &str, target: &str) -> String {
    terminal(
        dir,
        &on(
            socket,
            &[
                "spawn",
                "--json",
                "--target",
                target,
                "--",
                "sh",
                "-c",
                "sleep 600",
            ],
        ),
    )
}

fn stored_split(arrangements: &[serde_json::Value]) -> &serde_json::Value {
    arrangements
        .iter()
        .find_map(|record| record["groups"][0]["tree"].get("split"))
        .expect("the session has a split")
}

#[test]
#[ignore = "spawns a real server; runs in the e2e lane"]
fn a_three_tab_slot_survives_a_server_restart() {
    let dir = TempDir::new().expect("tempdir");
    let dir = dir.path();
    prepare_dirs(dir);
    let socket = dir.join("phux2.sock");
    let socket = socket.to_str().expect("utf-8 path");
    let server = start_server(dir, &[], &[]);

    let a = terminal(
        dir,
        &on(
            socket,
            &["new", "--json", "-s", "work", "--", "sh", "-c", "sleep 600"],
        ),
    );
    let b = spawn(dir, socket, &a);
    let c = spawn(dir, socket, &a);
    await_success(dir, &on(socket, &["slot", "add", &b, "--to", &a]), NO_ENV);
    let added = json_doc(&await_success(
        dir,
        &on(socket, &["slot", "add", &c, "--to", &a, "--json"]),
        NO_ENV,
    ));
    assert_eq!(added["operation"], "slot-add", "{added}");
    assert_eq!(stored_slots(dir), [(2, 0)], "one slot: a, then b and c");
    await_success(dir, &on(socket, &["slot", "next", &a]), NO_ENV);
    assert_eq!(stored_slots(dir), [(2, 1)], "the default moved on to b");

    drop(server);
    let _server = start_server(dir, &[], &[]);
    await_success(dir, &on(socket, &["ls"]), NO_ENV);
    assert_eq!(stored_slots(dir), [(2, 1)], "the slot survives the restart");
}

#[test]
#[ignore = "spawns a real server; runs in the e2e lane"]
fn swapping_a_hidden_tab_moves_its_whole_slot() {
    let dir = TempDir::new().expect("tempdir");
    let dir = dir.path();
    prepare_dirs(dir);
    let socket = dir.join("phux2.sock");
    let socket = socket.to_str().expect("utf-8 path");
    let _server = start_server(dir, &[], &[]);

    let shown = terminal(
        dir,
        &on(
            socket,
            &["new", "--json", "-s", "work", "--", "sh", "-c", "sleep 600"],
        ),
    );
    let hidden = spawn(dir, socket, &shown);
    let other = spawn(dir, socket, &shown);
    await_success(
        dir,
        &on(socket, &["slot", "add", &hidden, "--to", &shown]),
        NO_ENV,
    );
    let before = stored_arrangements(dir);
    let split = stored_split(&before);
    assert_eq!(split["left"]["leaf"]["tabs"].as_array().unwrap().len(), 1);
    assert!(split["right"].get("leaf").is_some());

    let swapped = phux(dir, &on(socket, &["swap-pane", &hidden, &other]));
    assert!(swapped.status.success(), "{}", text(&swapped.stderr));
    let after = stored_arrangements(dir);
    let swapped_split = stored_split(&after);
    assert_eq!(swapped_split["left"], split["right"]);
    assert_eq!(swapped_split["right"], split["left"]);
    assert_eq!(swapped_split["ratio"], split["ratio"]);
    assert_eq!(swapped_split["dir"], split["dir"]);

    for command in ["swap-pane", "mv"] {
        let refused = phux(dir, &on(socket, &[command, "--json", &shown, &hidden]));
        assert_eq!(refused.status.code(), Some(2), "{}", text(&refused.stderr));
        let error: serde_json::Value = serde_json::from_slice(&refused.stderr).unwrap();
        assert_eq!(
            error["error"]["code"],
            phux_client::contract::codes::SAME_PANE,
            "{command} targeted the same slot",
        );
    }
    assert_eq!(stored_arrangements(dir), after);
}
#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn spawn_session_places_a_pane_in_an_existing_empty_session() {
    let server = crate::common::ServerGuard::builder("spawn-session")
        .seed_command("exec sleep 600")
        .start();
    server.json(&["new", "-s", "fleet", "--empty", "--json"]);
    server.json(&["new", "-s", "newest", "--empty", "--json"]);
    let args = [
        "spawn",
        "--session",
        "fleet",
        "--idempotency-key",
        "00000000000000000000000000000051",
        "--json",
        "--",
        "/bin/sleep",
        "600",
    ];
    let created = server.json(&args);
    let id = created["terminal_id"].as_u64().expect("terminal id");
    let pane = format!("@{id}");
    assert_eq!(
        server.json(&["resource", "show", &pane, "--json"])["session"],
        "fleet"
    );
    let replay = server.json(&args);
    assert_eq!(replay["terminal_id"], id, "{replay}");
    assert_eq!(replay["replayed"], true, "{replay}");
    let (code, _, stderr) = server.run(&[
        "spawn",
        "--session",
        "missing",
        "--json",
        "--",
        "/bin/sleep",
        "600",
    ]);
    assert_ne!(code, 0, "{stderr}");
    assert!(stderr.contains("missing"), "{stderr}");
    let listing = server.json(&["ls", "--json"]);
    assert_eq!(
        listing["terminals"].as_array().unwrap().len(),
        2,
        "{listing}"
    );
}
