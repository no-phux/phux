//! `phux run` / `phux wait` against a real PTY-backed server: `run` mirrors
//! the command's exit code, `run --json` emits the `RunResult` contract, and
//! `wait --until` exits 0 on the marker and 124 on timeout. The nonzero case
//! uses a `(exit 7)` subshell so the pane's shell survives.

use crate::common;

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use common::ServerGuard;

const SESSION: &str = "work";

/// A headless `phux watch --json` subprocess with its stdout decoded by a
/// background line reader. Killed on drop so assertion failures cannot leak it.
struct WatchGuard {
    child: Child,
    lines: Receiver<String>,
}

impl Drop for WatchGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl WatchGuard {
    /// Re-trigger output until the watcher observes one ordered dirty -> idle
    /// pair. The bounded receive is both the readiness probe and the retry
    /// cadence, so a slow subscription cannot lose the first trigger.
    fn trigger_and_wait_for_dirty_idle(&self, mut trigger: impl FnMut()) {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut saw_dirty = false;
        trigger();
        while Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let retry_after = if saw_dirty {
                remaining
            } else {
                remaining.min(Duration::from_millis(100))
            };
            let line = match self.lines.recv_timeout(retry_after) {
                Ok(line) => line,
                Err(mpsc::RecvTimeoutError::Timeout) if !saw_dirty => {
                    trigger();
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(err) => panic!("watch did not produce dirty -> idle: {err}"),
            };
            let event: serde_json::Value = serde_json::from_str(&line)
                .unwrap_or_else(|err| panic!("watch emitted invalid JSON {line:?}: {err}"));
            match event["event"].as_str() {
                Some("dirty") => saw_dirty = true,
                Some("idle") if saw_dirty => return,
                _ => {}
            }
        }
        panic!("watch did not produce dirty -> idle within 5s");
    }
}

impl ServerGuard {
    /// Start the real CLI watcher without attaching to the pane. Its only
    /// server interaction is target resolution followed by event subscription.
    fn watch_json(&self) -> WatchGuard {
        let mut child = phux_command(&self.socket, &["watch", "--json", SESSION])
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn phux watch --json");
        let stdout = child.stdout.take().expect("watch stdout pipe");
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        WatchGuard { child, lines }
    }
}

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
fn run_mirrors_exit_codes_and_resolves_selectors() {
    let server = ServerGuard::start("run-wait");
    for (command, code) in [("true", 0), ("false", 1), ("(exit 7)", 7), ("true", 0)] {
        assert_eq!(
            run_status(&server, &["run", SESSION, command]),
            code,
            "`phux run work {command:?}`"
        );
    }
    for selector in ["work:0", "work:0.0", "@1"] {
        assert_eq!(
            run_status(&server, &["run", "--timeout", "15", selector, "true"]),
            0,
            "`phux run {selector}` must resolve"
        );
    }
    let (code, stderr) = run_status_and_stderr(
        &server.socket,
        &["run", "--timeout", "5", "no-such-session-qzx", "true"],
    );
    assert_eq!(code, 1, "an unresolvable target exits 1");
    assert!(stderr.contains("no such target"), "{stderr}");
}

#[test]
#[ignore = "spawns a real phux server; starves in the full parallel pool. Run via `just e2e`."]
fn wait_until_meets_the_marker_or_times_out() {
    let server = ServerGuard::start("run-wait");
    let send = ["send-keys", "work:0.0", "echo WAIT_MARKER_XYZ", "Enter"];
    assert_eq!(run_status(&server, &send), 0);
    let wait = |marker: &str, timeout: &str| {
        run_status(
            &server,
            &["wait", "@1", "--until", marker, "--timeout", timeout],
        )
    };
    assert_eq!(wait("WAIT_MARKER_XYZ", "5"), 0);
    assert_eq!(wait("STRING_THAT_NEVER_APPEARS_QZX", "1"), 124);
    // `--json` prints the screen with `phux_wait`'s `outcome` and `polls`.
    for (marker, outcome, exit) in [
        ("WAIT_MARKER_XYZ", "met", 0),
        ("STRING_THAT_NEVER_APPEARS_QZX", "timed_out", 124),
    ] {
        let argv = ["wait", "@1", "--json", "--until", marker, "--timeout", "1"];
        let (code, stdout, stderr) = server.run(&argv);
        assert_eq!(code, exit, "{stderr}");
        let doc: serde_json::Value = serde_json::from_str(&stdout).unwrap_or_default();
        assert_eq!(doc["outcome"], outcome, "{stdout}");
        assert!(
            doc["polls"].as_u64().is_some_and(|polls| polls > 0),
            "{doc}"
        );
        assert!(doc["lines"].is_array(), "{doc}");
    }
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

#[test]
#[ignore = "spawns a real phux server; starves in the full parallel pool. Run via `just e2e`."]
fn headless_watch_json_receives_repeatable_dirty_idle_cycles() {
    let server = ServerGuard::start("run-wait");
    let watch = server.watch_json();

    watch.trigger_and_wait_for_dirty_idle(|| {
        assert_eq!(
            run_status(
                &server,
                &["send-keys", SESSION, "printf WATCH_CYCLE_ONE", "Enter"],
            ),
            0,
        );
    });

    watch.trigger_and_wait_for_dirty_idle(|| {
        assert_eq!(
            run_status(
                &server,
                &["send-keys", SESSION, "printf WATCH_CYCLE_TWO", "Enter"],
            ),
            0,
        );
    });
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

/// `#tag` addresses every pane that has it: `send-keys` writes to each, and
/// a verb that reads one screen refuses to pick one of them.
#[test]
fn a_tag_on_two_panes_reaches_both_or_is_refused() {
    let server = ServerGuard::start("tag-every-match");
    let panes = [
        server.spawn_pane(Path::new("/bin/cat")),
        server.spawn_pane(Path::new("/bin/cat")),
    ];
    let ids = panes.map(|id| format!("@{id}"));
    for id in &ids {
        assert_eq!(run_status(&server, &["tag", "add", id, "tests"]), 0);
    }

    let receipt = run_stdout(
        &server,
        &["send-keys", "--json", "#tests", "tagged-line", "Enter"],
    );
    let receipt: serde_json::Value = serde_json::from_str(&receipt).expect("receipt");
    assert_eq!(
        receipt["terminal_ids"],
        serde_json::json!(panes),
        "{receipt}"
    );
    // The fields `phux_send_keys` returns too.
    assert_eq!(receipt["pane"], ids[0], "{receipt}");
    assert_eq!(receipt["events"], 2, "{receipt}");
    let pasted = run_stdout(&server, &["paste", "--json", &ids[0], "x"]);
    let pasted: serde_json::Value = serde_json::from_str(&pasted).expect("receipt");
    assert_eq!(pasted["pane"], ids[0], "{pasted}");
    assert_eq!(pasted["untrusted"], false, "{pasted}");
    for id in &ids {
        common::await_value(
            "the line in every tagged pane",
            Duration::from_secs(20),
            || run_stdout(&server, &["snapshot", id]),
            |screen| screen.contains("tagged-line"),
        );
    }

    let (code, _, stderr) = server.run(&["snapshot", "#tests"]);
    assert_eq!(code, 2, "{stderr}");
    let want = format!(
        "#tests matches 2 panes ({} in work, {} in work); name one",
        ids[0], ids[1]
    );
    assert!(stderr.contains(&want), "{stderr}");
}

/// `spawn --target` and the agent verbs refuse a tag on two panes with the
/// same sentence, and still act on a tag with one match.
#[test]
fn spawn_and_agent_verbs_refuse_a_tag_on_two_panes() {
    let server = ServerGuard::start("tag-pickers");
    // Before the spawns, `work` is the seed pane alone: a leaf a placed spawn
    // can split.
    assert_eq!(run_status(&server, &["tag", "add", SESSION, "solo"]), 0);
    let ids = [
        server.spawn_pane(Path::new("/bin/cat")),
        server.spawn_pane(Path::new("/bin/cat")),
    ]
    .map(|id| format!("@{id}"));
    for id in &ids {
        assert_eq!(run_status(&server, &["tag", "add", id, "tests"]), 0);
    }
    let want = format!(
        "#tests matches 2 panes ({} in work, {} in work); name one",
        ids[0], ids[1]
    );

    for args in [
        &["spawn", "--target", "#tests", "--", "/bin/cat"][..],
        &["agent", "show", "#tests"],
        &["agent", "set", "#tests", "--name", "x"],
        &["agent", "emit", "#tests", "--type", "stop", "--data", "{}"],
    ] {
        let (code, _, stderr) = server.run(args);
        assert_eq!(code, 2, "{args:?}: {stderr}");
        assert!(stderr.contains(&want), "{args:?}: {stderr}");
    }

    assert_eq!(
        run_status(&server, &["agent", "set", "#solo", "--name", "x"]),
        0
    );
    let (code, _, stderr) = server.run(&["spawn", "--target", "#solo", "--", "/bin/cat"]);
    assert_eq!(code, 0, "{stderr}");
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

#[test]
#[ignore = "spawns a real phux server; starves in the full parallel pool. Run via `just e2e`."]
fn percent_name_reaches_tag_and_kill_and_agent_list_marks_it() {
    let server = ServerGuard::start("run-wait");
    let address_of = |server: &ServerGuard| {
        let listed = run_stdout(server, &["agent", "list", "--json"]);
        let doc: serde_json::Value = serde_json::from_str(&listed).expect("agent list --json");
        let agent = doc["agents"][0].clone();
        (agent["address"].clone(), agent["address_refusal"].clone())
    };

    // A chosen name: addressable, and `tag` reaches it.
    assert_eq!(
        run_status(&server, &["agent", "set", SESSION, "--name", "build"]),
        0
    );
    assert_eq!(
        address_of(&server),
        (serde_json::json!("%build"), serde_json::Value::Null)
    );
    assert_eq!(run_status(&server, &["tag", "add", "%build", "ci"]), 0);
    let listed = run_stdout(&server, &["tag", "ls", "%build", "--json"]);
    let doc: serde_json::Value = serde_json::from_str(&listed).expect("tag ls --json");
    assert_eq!(doc["terminals"][0]["tags"], serde_json::json!(["ci"]));
    assert_eq!(run_status(&server, &["tag", "ls", "%ghost"]), 1, "a miss");
    assert_eq!(run_status(&server, &["kill", "--yes", "%ghost"]), 1);

    // A name equal to its kind addresses the pane like any other name.
    assert_eq!(
        run_status(
            &server,
            &[
                "agent", "set", SESSION, "--name", "claude", "--kind", "claude"
            ]
        ),
        0
    );
    assert_eq!(
        address_of(&server),
        (serde_json::json!("%claude"), serde_json::Value::Null)
    );
    assert_eq!(run_status(&server, &["tag", "ls", "%claude"]), 0);

    // Named again, `kill %name` tears down exactly that pane.
    assert_eq!(
        run_status(&server, &["agent", "set", SESSION, "--name", "build"]),
        0
    );
    assert_eq!(run_status(&server, &["kill", "--yes", "%build"]), 0);
}
