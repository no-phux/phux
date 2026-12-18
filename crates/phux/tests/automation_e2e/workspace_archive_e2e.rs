use crate::common;

use phux_client::attach::connection::Connection;
use phux_client::org::OrgInventory;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

mod archive;
mod project;
mod restore;

fn start(session: &str) -> common::ServerGuard {
    common::ServerGuard::builder("wa").session(session).start()
}

fn run(args: &[&str]) -> (i32, String, String) {
    run_in(args, None)
}

/// Run `phux` with the process's isolated XDG dirs, or with `xdg` as
/// `XDG_CONFIG_HOME` when given.
fn run_in(args: &[&str], xdg: Option<&Path>) -> (i32, String, String) {
    let mut cmd = common::phux_cmd(crate::runner::phux_bin());
    if let Some(xdg) = xdg {
        cmd.env("XDG_CONFIG_HOME", xdg);
    }
    output(cmd.args(args))
}

fn output(cmd: &mut Command) -> (i32, String, String) {
    common::Out::of(cmd).into_parts()
}

/// `run_in` that must exit 0; returns stdout.
fn ok(args: &[&str], xdg: Option<&Path>) -> String {
    let (code, stdout, stderr) = run_in(args, xdg);
    assert_eq!(code, 0, "phux {args:?}: {stdout} {stderr}");
    stdout
}

fn export(socket: &str, path: &Path, xdg: Option<&Path>) -> Value {
    let path_arg = path.to_str().expect("utf-8 archive");
    let stdout = ok(
        &[
            "archive", "export", "--socket", socket, "--output", path_arg,
        ],
        xdg,
    );
    assert!(stdout.is_empty(), "{stdout}");
    serde_json::from_slice(&std::fs::read(path).expect("read archive")).expect("archive JSON")
}

/// `archive import` of `path` into `socket`, which must restore `name`.
fn import(path: &Path, socket: &str, name: &str, xdg: Option<&Path>) -> Value {
    let path_arg = path.to_str().expect("utf-8 archive");
    let summary = ok(&["archive", "import", path_arg, "--socket", socket], xdg);
    let summary: Value = serde_json::from_str(&summary).expect("restore summary JSON");
    assert!(
        summary["failed"].as_array().is_none_or(Vec::is_empty),
        "restore must not report a failure: {summary}"
    );
    assert!(
        summary["restored"]
            .as_array()
            .expect("restored array")
            .iter()
            .any(|restored| restored == name),
        "{name} must be restored: {summary}"
    );
    summary
}

/// [`import`], then `restore` of `name`: an import starts nothing (R16);
/// `phux restore` starts the dormant panes.
fn import_and_restore(path: &Path, socket: &str, name: &str, xdg: Option<&Path>) -> Value {
    let summary = import(path, socket, name, xdg);
    ok(&["restore", name, "--socket", socket], xdg);
    summary
}

fn archived<'a>(archive: &'a Value, name: &str) -> &'a Value {
    archive["sessions"]
        .as_array()
        .expect("sessions array")
        .iter()
        .find(|session| session["name"] == name)
        .unwrap_or_else(|| panic!("archive names no {name:?} session: {archive}"))
}

fn archived_mut<'a>(archive: &'a mut Value, name: &str) -> &'a mut Value {
    archive["sessions"]
        .as_array_mut()
        .expect("sessions array")
        .iter_mut()
        .find(|session| session["name"] == name)
        .expect("archived session")
}

fn session_windows<'a>(archive: &'a Value, name: &str) -> &'a Vec<Value> {
    archived(archive, name)["windows"]
        .as_array()
        .unwrap_or_else(|| panic!("{name:?} session has no windows array: {archive}"))
}

fn total_panes(windows: &[Value]) -> usize {
    windows
        .iter()
        .map(|window| window["panes"].as_array().map_or(0, Vec::len))
        .sum()
}

/// Ambient budget for a fake agent's `/bin/sh` to run at all (a loaded box
/// has taken ~8s); `phux wait` returns as soon as the line appears.
const AGENT_PAINT_BUDGET_SECS: &str = "60";

/// Subject budget for a specific line once the agent is painting: it writes
/// every line in one burst, so a timeout here means the argv is wrong.
const AGENT_LINE_BUDGET_SECS: &str = "5";

fn wait_until(socket: &str, target: &str, marker: &str, budget: &str) -> (i32, String) {
    let (code, _, stderr) = run(&[
        "wait",
        "--until",
        marker,
        "--timeout",
        budget,
        "--socket",
        socket,
        target,
    ]);
    (code, stderr)
}

/// Wait for `target` to paint at all (ambient budget), then for `marker`
/// (subject budget), so load cannot masquerade as a contract failure.
fn wait_painted_then(socket: &str, target: &str, marker: &str) {
    let (code, stderr) = wait_until(socket, target, "FAKE_AGENT_ARGS=", AGENT_PAINT_BUDGET_SECS);
    assert_eq!(
        code, 0,
        "{target} never painted within {AGENT_PAINT_BUDGET_SECS}s (environment, not contract): {stderr}"
    );
    let (code, stderr) = wait_until(socket, target, marker, AGENT_LINE_BUDGET_SECS);
    assert_eq!(code, 0, "{target} never printed {marker:?}: {stderr}");
}

/// Kill `selector`, then poll until it is gone from `socket`'s registry
/// (ambient budget: each poll forks a `phux`).
fn kill_and_wait_absent(socket: &str, selector: &str) {
    ok(&["kill", "--yes", "--socket", socket, selector], None);
    let budget = Duration::from_secs(60);
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline {
        let (code, _, _) = run(&["snapshot", "--json", "--socket", socket, selector]);
        if code != 0 {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("{selector} was still present {budget:?} after kill");
}

fn with_org<T>(socket: &str, read: impl AsyncFnOnce(&mut Connection, OrgInventory) -> T) -> T {
    let runtime = crate::common::runtime();
    runtime.block_on(async {
        let mut conn = Connection::connect(Path::new(socket))
            .await
            .expect("connect organization");
        let records =
            phux_client::org::fetch(&mut conn, phux_protocol::wire::frame::OrgFilter::All, 1)
                .await
                .expect("organization records");
        read(&mut conn, records).await
    })
}

fn live_terminals(socket: &str, name: &str) -> Vec<u32> {
    with_org(socket, async |_, records| {
        let session = records.session_named(name).expect("session");
        records
            .members(&session.key)
            .filter_map(|resource| resource.live.as_ref()?.local_id())
            .collect()
    })
}

fn session_attrs(socket: &str, name: &str) -> Vec<(String, String)> {
    with_org(socket, async |_, records| {
        records
            .session_named(name)
            .expect("named organization session")
            .attrs
            .clone()
    })
}

fn arranged_terminal(socket: &str, name: &str, terminal_id: u32) -> bool {
    use phux_protocol::wire::frame::{ArrangementNode, EntryTarget};
    with_org(socket, async |conn, records| {
        let session = records.session_named(name).expect("named session");
        let resource = records
            .members(&session.key)
            .find(|resource| {
                resource
                    .live
                    .as_ref()
                    .and_then(phux_protocol::ids::ResourceId::local_id)
                    == Some(terminal_id)
            })
            .expect("reopened resource");
        let arrangement = session.arrangement.expect("session arrangement");
        let document = phux_client::org::arrangement(conn, 3, arrangement)
            .await
            .expect("read arrangement")
            .document;
        document.groups.iter().any(|group| {
            matches!(&group.tree, ArrangementNode::Leaf(entry)
                if entry.target == EntryTarget::Member(resource.key))
        })
    })
}

fn assert_attrs(socket: &str, name: &str, expected: &[(&str, &str)]) {
    let attrs = session_attrs(socket, name);
    for (key, value) in expected {
        assert_eq!(attr(&attrs, key), Some(*value), "{name} {key}: {attrs:?}");
    }
}

fn attr<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}
