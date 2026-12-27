//! Binary-level tests for `phux new --empty` with no server running.
//! The server it starts carries no seed session, so the only
//! session is the empty one that was asked for, including when that session
//! is named `default`, the name an ordinary auto-spawn would have seeded.

use crate::common;

use std::path::{Path, PathBuf};

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn detailed_listing_includes_panes_without_agents() {
    let server = common::ServerGuard::builder("ls-detail")
        .seed_command("exec sleep 600")
        .start();
    let pane = server.json(&["ls", "--json"])["terminals"][0]
        .as_str()
        .expect("seed terminal")
        .to_owned();
    let listing = server.success(&["ls", "-l"]);
    let mut lines = listing.lines().map(str::trim);
    assert!(lines.any(|line| line.starts_with("work ")), "{listing}");
    assert!(lines.any(|line| line == pane), "{listing}");
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn session_listing_json_accepts_scope_and_detail() {
    let server = common::ServerGuard::builder("ls-json")
        .seed_command("exec sleep 600")
        .start();
    let original = server.json(&["ls", "--json"]);
    assert!(original["sessions"][0].get("panes").is_none(), "{original}");
    let pane = &original["terminals"][0];
    let other = server.json(&["new", "-s", "other", "--json", "--", "/bin/sleep", "600"]);
    for args in [
        &["ls", "work", "--json"][..],
        &["ls", "-l", "work", "--json"][..],
    ] {
        let scoped = server.json(args);
        let [session] = scoped["sessions"].as_array().expect("sessions").as_slice() else {
            panic!("{scoped}");
        };
        assert_eq!(session["name"], "work", "{scoped}");
        assert_eq!(session["panes"][0]["id"], *pane, "{scoped}");
        assert_eq!(scoped["terminals"], serde_json::json!([pane]), "{scoped}");
        assert_eq!(scoped["resources"][0]["id"], *pane, "{scoped}");
        assert_eq!(scoped["resources"].as_array().unwrap().len(), 1);
        assert_eq!(scoped["hosts"][0]["sessions"].as_array().unwrap().len(), 1);
    }
    let detailed = server.json(&["ls", "-l", "--json"]);
    assert_eq!(
        detailed["sessions"][0]["panes"][0]["id"],
        format!("@{}", other["terminal_id"])
    );
    assert_eq!(detailed["sessions"][1]["panes"][0]["id"], *pane);
    let (code, stdout, stderr) = server.run(&["ls", "missing", "--json"]);
    assert_eq!(code, 1, "{stderr}");
    assert!(stdout.is_empty(), "{stdout}");
    let error: serde_json::Value = serde_json::from_str(&stderr).expect("JSON error");
    assert_eq!(error["error"]["code"], "no_such_target", "{error}");
}

fn session_names(socket: &Path) -> Vec<String> {
    let out = common::backstopped(socket, &["ls", "--json"]);
    assert!(
        out.success(),
        "phux ls --json failed.\nstderr: {}",
        out.stderr
    );
    let doc: serde_json::Value = serde_json::from_str(&out.stdout).expect("ls json");
    doc["sessions"]
        .as_array()
        .expect("sessions array")
        .iter()
        .map(|s| s["name"].as_str().expect("session name").to_owned())
        .collect()
}

/// A server auto-spawned by `phux new --empty --json -s NAME` on a fresh
/// socket, its pid captured so the guard can reap it.
fn parked_server(name: &str) -> (tempfile::TempDir, PathBuf, common::AutoSpawnedServer) {
    let dir = tempfile::tempdir().expect("tempdir");
    let socket = dir.path().join("phux2.sock");
    let first = common::backstopped(&socket, &["new", "--empty", "--json", "-s", name]);
    let mut server = common::AutoSpawnedServer::new(crate::runner::phux_bin(), socket.clone());
    assert!(first.success(), "{first:?}");
    server.capture_pid();
    (dir, socket, server)
}

/// `phux new --empty --json -s NAME` against no server: the server it starts
/// holds exactly one session, the empty `NAME`.
fn new_empty_starts_only(name: &str) {
    let dir = tempfile::tempdir().expect("tempdir");
    let socket = dir.path().join("phux2.sock");
    let out = common::backstopped(&socket, &["new", "--empty", "--json", "-s", name]);
    let mut server = common::AutoSpawnedServer::new(crate::runner::phux_bin(), socket.clone());
    assert!(
        out.success(),
        "phux new --empty must start a server and create {name:?}.\nstderr: {}",
        out.stderr
    );
    server.capture_pid();

    let doc: serde_json::Value = serde_json::from_str(&out.stdout).expect("new json");
    assert_eq!(doc["session"], name);
    assert_eq!(doc["empty"], true);
    assert!(doc["terminal_id"].is_null());
    assert_eq!(session_names(&socket), [name]);

    drop(server);
    drop(dir);
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn new_empty_named_default_without_a_server_succeeds() {
    new_empty_starts_only("default");
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn new_json_for_a_taken_name_is_a_json_error() {
    let (dir, socket, server) = parked_server("taken");

    for args in [
        &["new", "--empty", "--json", "-s", "taken"][..],
        &["new", "--json", "-s", "taken"][..],
    ] {
        let out = common::backstopped(&socket, args);
        assert_eq!(out.code, 1, "{args:?}: {out:?}");
        let doc = out.json_error();
        assert_eq!(doc["error"]["code"], "session_exists", "{doc}");
        assert_eq!(doc["exit_code"], 1, "{doc}");
        assert!(
            doc["remedy"]
                .as_str()
                .is_some_and(|r| r.contains("phux attach taken")),
            "{doc}"
        );
    }

    drop(server);
    drop(dir);
}

/// A seed pane that ends before its layout is stored (a command that exits
/// at once) still makes `phux new --json` answer success with the terminal
/// id (#2403). One that never executes (not on PATH) answers
/// `spawn_failed` with the reason instead of success or a layout error. The
/// race is timing dependent, so it is run many times.
#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn new_json_answers_a_brief_seed_and_names_a_missing_one() {
    let (dir, socket, server) = parked_server("parked");

    for i in 0..40 {
        let name = format!("brief{i}");
        if i % 2 == 0 {
            let out = common::backstopped(&socket, &["new", "--json", "-s", &name, "--", "true"]);
            assert!(
                out.success(),
                "{name} must be created.\nstderr: {}",
                out.stderr
            );
            let doc: serde_json::Value = serde_json::from_str(&out.stdout).expect("new json");
            assert_eq!(doc["session"], name.as_str(), "{doc}");
            assert!(doc["terminal_id"].is_u64(), "{doc}");
            continue;
        }
        let seed = "/nonexistent/phux-seed";
        let out = common::backstopped(&socket, &["new", "--json", "-s", &name, "--", seed]);
        assert!(
            !out.success(),
            "{name} ({seed}) must fail.\nstdout: {}",
            out.stdout
        );
        let doc: serde_json::Value = serde_json::from_str(&out.stderr).expect("error json");
        assert_eq!(doc["error"]["code"], "spawn_failed", "{doc}");
        assert!(
            doc["error"]["message"]
                .as_str()
                .is_some_and(|m| m.contains("command not found")),
            "{doc}"
        );
    }

    drop(server);
    drop(dir);
}
