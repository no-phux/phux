use crate::common;

use serde_json::Value;
use std::path::Path;
use std::process::Command;

mod archive;

fn start(session: &str) -> common::ServerGuard {
    common::ServerGuard::builder("wa").session(session).start()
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

fn session_windows<'a>(archive: &'a Value, name: &str) -> &'a Vec<Value> {
    archived(archive, name)["windows"]
        .as_array()
        .unwrap_or_else(|| panic!("{name:?} session has no windows array: {archive}"))
}
