//! `phux run` / `phux wait` against a real PTY-backed server: `run` mirrors
//! the command's exit code, `run --json` emits the `RunResult` contract, and
//! `wait --until` exits 0 on the marker and 124 on timeout. The nonzero case
//! uses a `(exit 7)` subshell so the pane's shell survives.

use crate::common;

use std::path::Path;
use std::process::{Command, Stdio};

use common::ServerGuard;

const SESSION: &str = "work";

/// `phux <verb> --socket <sock> <rest...>`: `--socket` goes right after the
/// verb because `run`/`wait`/`send-keys` take a trailing command that would
/// swallow it.
fn phux_command(socket: &Path, args: &[&str]) -> Command {
    let (verb, rest) = args.split_first().expect("at least a verb");
    let mut command = common::phux_cmd(crate::runner::phux_bin());
    command
        .arg(verb)
        .arg("--socket")
        .arg(socket)
        .args(rest)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    command
}

fn run_status(server: &ServerGuard, args: &[&str]) -> i32 {
    let status = phux_command(&server.socket, args)
        .stdout(Stdio::null())
        .status()
        .expect("run phux verb");
    status
        .code()
        .unwrap_or_else(|| panic!("phux {args:?} terminated by signal: {status:?}"))
}

fn run_stdout(server: &ServerGuard, args: &[&str]) -> String {
    let out = phux_command(&server.socket, args)
        .output()
        .expect("run phux verb with output");
    assert!(
        out.status.success(),
        "phux {args:?} exited {:?}; stdout={}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
#[ignore = "spawns a real phux server; starves in the full parallel pool. Run via `just e2e`."]
fn run_mirrors_exit_codes_and_takes_a_panes_number() {
    let server = ServerGuard::start("run-wait");
    for (command, code) in [("true", 0), ("false", 1), ("(exit 7)", 7), ("true", 0)] {
        assert_eq!(
            run_status(&server, &["run", SESSION, command]),
            code,
            "`phux run work {command:?}`"
        );
    }
    assert_eq!(
        run_status(&server, &["run", "--timeout", "15", "@1", "true"]),
        0
    );
    let (code, stderr) = run_status_and_stderr(
        &server.socket,
        &["run", "--timeout", "5", "no-such-session-qzx", "true"],
    );
    assert_eq!(code, 1, "an unresolvable target exits 1");
    assert!(stderr.contains("nothing here is called that"), "{stderr}");
}

#[test]
#[ignore = "spawns a real phux server; starves in the full parallel pool. Run via `just e2e`."]
fn run_json_reports_output_and_clean_exit() {
    let server = ServerGuard::start("run-wait");
    // `--json` MUST precede the trailing command, or it is swallowed into
    // it (documented in the `run` help text).
    let stdout = run_stdout(&server, &["run", "--json", SESSION, "echo HELLO_E2E"]);
    let v: serde_json::Value =
        serde_json::from_str(&stdout).expect("`phux run --json` should emit valid JSON");
    assert_eq!(v["exit_code"], 0, "echo should exit 0; got {stdout}");
    assert_eq!(
        v["truncated"], false,
        "single-line echo output should not be truncated; got {stdout}"
    );
    let output = v["output"]
        .as_str()
        .expect("`output` field should be a string");
    assert!(
        output.contains("HELLO_E2E"),
        "captured output should contain the echoed marker; got {output:?}"
    );
}

/// Run a verb capturing exit code and stderr together — for asserting the
/// diagnostic on a selector that fails to parse or resolve.
fn run_status_and_stderr(socket: &Path, args: &[&str]) -> (i32, String) {
    let out = phux_command(socket, args)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .expect("run phux verb with stderr");
    let code = out
        .status
        .code()
        .unwrap_or_else(|| panic!("phux {args:?} terminated by signal: {:?}", out.status));
    (code, String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
#[ignore = "spawns a real phux server; starves in the full parallel pool. Run via `just e2e`."]
fn tag_round_trips_and_drives_the_hash_selector() {
    let server = ServerGuard::start("run-wait");

    // Tag the seed pane (resolving the whole session to its panes).
    assert_eq!(
        run_status(&server, &["tag", "add", SESSION, "build", "ci"]),
        0
    );

    // `tag ls` reflects the stored tags.
    let listed = run_stdout(&server, &["tag", "ls", SESSION]);
    assert!(
        listed.contains("build") && listed.contains("ci"),
        "`phux tag ls work` should list the tags; got: {listed}",
    );

    // The live `--json` document (shape pinned in `commands::tag` tests).
    let json_listed = run_stdout(&server, &["tag", "ls", SESSION, "--json"]);
    let doc: serde_json::Value =
        serde_json::from_str(&json_listed).expect("`phux tag ls --json` should emit valid JSON");
    assert_eq!(doc["schema_version"], 1, "document: {doc}");
    assert_eq!(doc["action"], "ls", "document: {doc}");
    let terminals = doc["terminals"]
        .as_array()
        .expect("`terminals` should be an array");
    assert_eq!(terminals.len(), 1, "one seed pane; document: {doc}");
    let tags: Vec<&str> = terminals[0]["tags"]
        .as_array()
        .expect("`tags` should be an array")
        .iter()
        .filter_map(serde_json::Value::as_str)
        .collect();
    assert_eq!(
        tags,
        ["build", "ci"],
        "the stored tags come back sorted; document: {doc}"
    );

    assert_eq!(run_status(&server, &["tag", "ls", "#build"]), 0);

    // Removing a tag drops it from the set.
    assert_eq!(run_status(&server, &["tag", "rm", "#build", "ci"]), 0);
    let after = run_stdout(&server, &["tag", "ls", SESSION]);
    assert!(
        after.contains("build") && !after.contains("ci"),
        "`ci` should be gone, `build` should remain; got: {after}",
    );

    // `#tag` drives a mutating verb: kill every Terminal tagged `build`.
    assert_eq!(run_status(&server, &["kill", "--yes", "#build"]), 0);
}

#[test]
#[ignore = "spawns a real phux server; starves in the full parallel pool. Run via `just e2e`."]
fn snapshot_format_html_writes_a_document() {
    let server = ServerGuard::start("run-wait");
    // Split so the marker appears only in the output, not the echoed line.
    assert_eq!(
        run_status(
            &server,
            &[
                "send-keys",
                SESSION,
                "printf '\\033[1;31m%s%s\\033[0m' SNAPSHOT_FORMAT _MARK",
                "Enter",
            ],
        ),
        0
    );
    assert_eq!(
        run_status(
            &server,
            &[
                "wait",
                SESSION,
                "--until",
                "SNAPSHOT_FORMAT_MARK",
                "--timeout",
                "5",
            ],
        ),
        0
    );

    let html = run_stdout(&server, &["snapshot", "--format", "html", SESSION]);
    assert!(
        html.contains("SNAPSHOT_FORMAT_MARK"),
        "the HTML capture must carry the pane's text, got: {html}",
    );
    assert!(
        html.contains('<'),
        "`--format html` must write a markup document, got: {html}",
    );

    let vt = run_stdout(&server, &["snapshot", "--format", "vt", SESSION]);
    assert!(!vt.is_empty());
    assert!(
        vt.contains("SNAPSHOT_FORMAT_MARK"),
        "the VT capture must carry the pane's text, got: {vt:?}",
    );
    assert!(
        vt.as_bytes().windows(2).any(|pair| pair == [0x1b, b'[']) && vt.contains('m'),
        "the VT capture must carry at least one SGR escape sequence, got: {vt:?}",
    );

    let json = run_stdout(
        &server,
        &["snapshot", "--json", "--format", "html", SESSION],
    );
    let doc: serde_json::Value =
        serde_json::from_str(&json).expect("--json --format html must emit valid JSON");
    assert_eq!(doc["rendered"]["format"], "html", "document: {doc}");
    assert!(
        doc["rendered"]["data"]
            .as_str()
            .is_some_and(|data| data.contains("SNAPSHOT_FORMAT_MARK")),
        "document: {doc}",
    );
}
