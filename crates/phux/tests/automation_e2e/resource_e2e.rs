//! Binary-level acceptance for the resource noun and the durability flags:
//! `phux spawn --retain`, `phux resource wait|show`,
//! `phux spawn --idempotency-key`, and `phux watch --after`, each run as its
//! own `phux` subprocess against a real PTY-backed `phux server`.

use crate::common;

use std::path::Path;
use std::process::{Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

const DEADLINE: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(50);

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn renamed_pane_is_addressable_and_reports_its_title() {
    let server = Server::start();
    let first = server.spawn(
        &[],
        &["/bin/sh", "-c", "printf label-first; exec sleep 600"],
    );
    server.0.success(&["rename", &first, "os-probe"]);
    let show = server.0.json(&["resource", "show", &first, "--json"]);
    assert_eq!(show["title"], "os-probe", "{show}");
    for target in ["os-probe", "work:os-probe"] {
        common::await_value(
            "output from the labeled pane",
            DEADLINE,
            || server.0.success(&["snapshot", target]),
            |screen| screen.contains("label-first"),
        );
    }

    let second = server
        .0
        .json(&["new", "-s", "other", "--json", "--", "/bin/sleep", "600"]);
    let second = format!("@{}", second["terminal_id"]);
    server.0.success(&["rename", &second, "os-probe"]);
    let (code, stdout, stderr) = server.0.run(&["snapshot", "os-probe", "--json"]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stdout.is_empty(), "{stdout}");
    let error: Value = serde_json::from_str(&stderr).expect("JSON error");
    assert_eq!(error["error"]["code"], "ambiguous_target", "{error}");
    assert!(error["error"]["message"].as_str().unwrap().contains(&first));
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains(&second)
    );
    assert!(
        server
            .0
            .success(&["snapshot", "work:os-probe"])
            .contains("label-first")
    );
}

struct Server(common::ServerGuard);

impl Server {
    fn start() -> Self {
        Self(
            common::ServerGuard::builder("resource")
                .seed_command("exec sleep 600")
                .start(),
        )
    }

    /// Run `phux --socket SOCKET ARGS...`. `--socket` goes first so a
    /// trailing `-- COMMAND` cannot swallow it.
    fn phux(&self, args: &[&str]) -> Output {
        phux_at(&self.0.socket, args)
    }

    fn json(&self, args: &[&str]) -> (Value, Output) {
        let out = self.phux(args);
        let doc = serde_json::from_slice(&out.stdout).unwrap_or_else(|err| {
            panic!(
                "`phux {}` did not print JSON ({err}): stdout={:?} stderr={:?}",
                args.join(" "),
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )
        });
        (doc, out)
    }

    fn spawn(&self, flags: &[&str], command: &[&str]) -> String {
        let mut args = vec!["spawn", "--json"];
        args.extend_from_slice(flags);
        args.push("--");
        args.extend_from_slice(command);
        let (doc, out) = self.json(&args);
        assert!(out.status.success(), "spawn failed: {out:?}");
        format!("@{}", doc["terminal_id"])
    }
}

impl Server {
    fn terminal_count(&self) -> usize {
        let (listing, _) = self.json(&["ls", "--json"]);
        listing["terminals"].as_array().expect("terminals").len()
    }
}

fn phux_at(socket: &Path, args: &[&str]) -> Output {
    common::phux_cmd(crate::runner::phux_bin())
        .arg("--socket")
        .arg(socket)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("run phux")
}

fn last_stderr_json(out: &Output) -> Value {
    let stderr = String::from_utf8_lossy(&out.stderr);
    let line = stderr.lines().last().unwrap_or_default().to_owned();
    serde_json::from_str(&line).unwrap_or_else(|err| panic!("stderr tail {line:?}: {err}"))
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn spawn_with_a_key_reused_for_another_command_is_an_idempotency_conflict() {
    const KEY: &str = "6e9f1d3b0f8c52d7b4a2f1e0d9c8b7a6";
    let server = Server::start();
    let spawn = |seconds| {
        server.phux(&[
            "spawn",
            "--json",
            "--idempotency-key",
            KEY,
            "--",
            "sleep",
            seconds,
        ])
    };
    let first = spawn("600");
    assert!(first.status.success(), "{first:?}");
    let conflict = spawn("601");
    assert_eq!(conflict.status.code(), Some(2), "{conflict:?}");
    assert!(conflict.stdout.is_empty(), "a refusal prints no document");
    assert_eq!(
        last_stderr_json(&conflict)["error"]["code"],
        "idempotency_conflict"
    );
    assert_eq!(server.terminal_count(), 2, "the conflict spawned nothing");
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn spawn_json_failures_keep_the_json_error_contract() {
    let server = Server::start();
    for (args, code) in [
        (
            &["spawn", "--json", "--target", "@999", "--", "sleep", "600"][..],
            "no_such_target",
        ),
        (
            &["spawn", "--json", "--", "/nonexistent/phux-e2e-command"][..],
            "spawn_failed",
        ),
    ] {
        let out = server.phux(args);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
        assert!(
            out.stdout.is_empty(),
            "{args:?}: a failure prints no document"
        );
        let doc = last_stderr_json(&out);
        assert_eq!(doc["error"]["code"], code, "{args:?}: {doc}");
        assert_eq!(doc["exit_code"], 1, "{args:?}: {doc}");
    }
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn placed_spawn_commits_once_and_keeps_its_own_retention() {
    const KEY: &str = "1d9f63e8c5b3a2f1e0d9c8b1a8e9146d";
    let server = Server::start();
    let (listing, _) = server.json(&["ls", "--json"]);
    let target = listing["terminals"][0].as_str().expect("the seed pane");
    let session = listing["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|session| session["name"] == "work")
        .unwrap()["key"]
        .as_str()
        .unwrap();
    let args = [
        "spawn",
        "--json",
        "--target",
        target,
        "--idempotency-key",
        KEY,
        "--",
        "sleep",
        "600",
    ];
    let (first, out) = server.json(&args);
    assert!(out.status.success(), "{out:?}");
    let (replay, out) = server.json(&args);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(first["terminal_id"], replay["terminal_id"]);
    assert_eq!(replay["replayed"], true);
    let (receipt, out) = server.json(&[
        "terminal",
        "operation",
        "--session",
        session,
        "--idempotency-key",
        KEY,
    ]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(receipt["terminal_id"], first["terminal_id"]);
    assert!(receipt["placement"]["entry"].is_string());

    // A placed spawn carries its own retention since the create grew a field for it.
    let out = server.phux(&["spawn", "--json", "--target", target, "--retain=30"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(server.terminal_count(), 3);
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn new_with_idempotency_key_twice_replays_the_first_create() {
    const KEY: &str = "7a0b2e4c1d9f63e8c5b3a2f1e0d9c8b7";
    let server = Server::start();
    let args = ["new", "-s", "keyed", "--json", "--idempotency-key", KEY];
    let (first, out) = server.json(&args);
    assert!(out.status.success(), "{out:?}");
    // Without the key, the client-side duplicate check would refuse this.
    let (second, out) = server.json(&args);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(first["session"], "keyed");
    assert_eq!(first["terminal_id"], second["terminal_id"]);
    let (listing, _) = server.json(&["ls", "--json"]);
    let named = listing["sessions"]
        .as_array()
        .expect("sessions")
        .iter()
        .filter(|session| session["name"] == "keyed")
        .count();
    assert_eq!(named, 1, "one session");
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn new_with_a_key_reused_for_another_request_registers_nothing() {
    const KEY: &str = "8b1c3f5d2e0a74f9d6c4b3a2f1e0d9c8";
    let server = Server::start();
    let first = server.phux(&["new", "-s", "alpha", "--json", "--idempotency-key", KEY]);
    assert!(first.status.success(), "{first:?}");
    // The key is the create's operation identity: the server refuses a
    // different request under it (`DuplicateOperation`) and publishes
    // nothing, and the error names the key as the cause.
    let reused = server.phux(&["new", "-s", "beta", "--json", "--idempotency-key", KEY]);
    assert_eq!(reused.status.code(), Some(1), "{reused:?}");
    assert!(reused.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&reused.stderr);
    assert!(stderr.contains("--idempotency-key"), "{stderr}");
    let error = last_stderr_json(&reused);
    assert_eq!(error["error"]["code"], "session_create_failed", "{error}");
    assert!(
        error["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("already belongs to another request")),
        "{error}"
    );
    let (listing, _) = server.json(&["ls", "--json"]);
    assert!(
        !listing["sessions"]
            .as_array()
            .expect("sessions")
            .iter()
            .any(|session| session["name"] == "beta"),
        "nothing was created: {listing}"
    );
}

/// `watch --after CURSOR @N` on a pane that closed unretained: the pane is
/// no longer in the inventory, but the replay still reaches its close.
///
/// The pane exits only once the test releases it, after the first watch has
/// its cursor: a timed exit could beat a loaded host's first
/// `watch` to the pane, and that watch must resolve a live `@N`. Every later
/// step resumes from that cursor, so none of them races the exit either.
#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn watch_after_cursor_replays_the_close_of_an_unretained_pane() {
    let server = Server::start();
    let gate = tempfile::tempdir().expect("release dir");
    let release = gate.path().join("release");
    let script = format!(
        "until [ -f '{}' ]; do sleep 0.01; done; exit 3",
        release.display()
    );
    let pane = server.spawn(&[], &["/bin/sh", "-c", &script]);
    let first = server.phux(&["watch", "--json", "--timeout", "0", &pane]);
    let cursor = last_stderr_json(&first)["cursor"]
        .as_str()
        .expect("a journaling server issues a cursor")
        .to_owned();
    std::fs::write(&release, b"").expect("release the pane");

    // Nobody is watching when the pane closes; it is not retained. The wait
    // resumes from the same cursor, so it finds the close whether it
    // subscribes before the exit or after the pane has left the inventory.
    let (doc, _) = server.json(&[
        "resource",
        "wait",
        "--json",
        "--after",
        &cursor,
        "--timeout",
        "20",
        &pane,
    ]);
    assert_eq!(doc["outcome"], "exited", "{doc}");
    assert_eq!(doc["retained"], false, "{doc}");

    let replay = watch_after_until(&server, &cursor, "pane_closed", &pane);
    assert_eq!(replay.status.code(), Some(0), "{replay:?}");
    let closed = ndjson_event(&replay, "pane_closed").expect("the missed close is replayed");
    assert!(closed["seq"].as_u64().is_some(), "{closed}");
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn resource_show_json_has_lifecycle_and_process() {
    let server = Server::start();
    let (listing, _) = server.json(&["ls", "--json"]);
    let seed = listing["terminals"][0]
        .as_str()
        .expect("the seed pane")
        .to_owned();
    let (doc, out) = server.json(&["resource", "show", "--json", &seed]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(doc["schema_version"], 1);
    assert_eq!(doc["kind"], "terminal");
    assert_eq!(doc["session"], "work");
    assert_eq!(doc["lifecycle"], "running");
    assert!(doc["exit"].is_null());
    assert!(doc["process"]["child"]["pid"].as_i64().is_some(), "{doc}");
    assert_eq!(doc["tags"], serde_json::json!([]));

    let (methods, out) = server.json(&["resource", "methods", "--json", &seed]);
    assert!(out.status.success());
    let screen = methods["methods"]
        .as_array()
        .expect("methods")
        .iter()
        .find(|method| method["name"] == "GET_SCREEN")
        .expect("GET_SCREEN is in the terminal facet");
    assert_eq!(screen["available"], true);
    assert_eq!(screen["mutating"], false);
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
#[expect(
    clippy::cognitive_complexity,
    reason = "one linear resource lifecycle through the CLI; every assert! scores as a branch"
)]
fn scripted_task_lifecycle_pha406() {
    const KEY: &str = "3c1a9e7f5d2b48c6a1f0e9d8c7b6a5f4";
    let server = Server::start();

    let spawn_args = [
        "spawn",
        "--json",
        "--retain=600",
        "--idempotency-key",
        KEY,
        "--",
        "/bin/sh",
        "-c",
        "exit 7",
    ];
    let (first, out) = server.json(&spawn_args);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(first["replayed"], false);
    let pane = format!("@{}", first["terminal_id"]);

    // A second spawn under the same key addresses the same task instead of
    // starting a duplicate.
    let (second, out) = server.json(&spawn_args);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(second["terminal_id"], first["terminal_id"], "one pane");
    assert_eq!(second["replayed"], true, "the retry is the replay path");
    assert_eq!(server.terminal_count(), 2);

    // A later process sees the exit race-free: whether it already happened
    // or is still coming, subscribe-then-read reports it. Only the cursor's
    // `server_id` half is used below.
    let (wait, out) = server.json(&["resource", "wait", "--json", "--timeout", "20", &pane]);
    assert_eq!(out.status.code(), Some(0), "{wait}");
    assert_eq!(wait["schema_version"], 1);
    assert_eq!(wait["resource"], pane.as_str());
    assert_eq!(wait["outcome"], "exited");
    assert_eq!(wait["exit"]["status"], 7);
    assert_eq!(wait["retained"], true);
    let server_id = wait["cursor"]
        .as_str()
        .and_then(|cursor| cursor.split_once(':'))
        .map(|(server_id, _seq)| server_id.to_owned())
        .expect("resource wait prints a server_id:seq cursor");

    // `resource show` reads the same exit facet off the retained pane.
    let (show, out) = server.json(&["resource", "show", "--json", &pane]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(show["lifecycle"], "exited");
    assert_eq!(show["exit"]["status"], 7);
    // `ls --json` lists the retained pane with its lifecycle and exit.
    let (listing, _) = server.json(&["ls", "--json"]);
    let row = listing["resources"]
        .as_array()
        .expect("resources")
        .iter()
        .find(|row| row["id"] == pane.as_str())
        .expect("the retained pane is listed");
    assert_eq!(row["lifecycle"], "exited");
    assert_eq!(row["exit"]["status"], 7);

    // Replaying from 0 up to `pane_spawned` yields a cursor that predates
    // the exit by journal order, not timing.
    let after_zero = format!("{server_id}:0");
    let spawn_replay = watch_after_until(&server, &after_zero, "pane_spawned", &pane);
    assert_eq!(spawn_replay.status.code(), Some(0), "{spawn_replay:?}");
    let spawn_cursor = last_stderr_json(&spawn_replay)["cursor"]
        .as_str()
        .expect("a journaling server issues a cursor")
        .to_owned();
    let spawn_seq: u64 = spawn_cursor
        .rsplit_once(':')
        .and_then(|(_server_id, seq)| seq.parse().ok())
        .expect("cursor has a numeric seq");

    // `watch --after` resumes from that spawn-anchored cursor and replays
    // the close nobody was watching for live.
    let replay = watch_after_until(&server, &spawn_cursor, "terminal_control", &pane);
    assert_eq!(replay.status.code(), Some(0), "{replay:?}");
    let control = ndjson_event(&replay, "terminal_control").expect("the missed exit is replayed");
    assert_eq!(control["action"], "exited");
    assert_eq!(control["exit_status"], 7);
    let control_seq = control["seq"]
        .as_u64()
        .expect("a journaling server stamps seq on terminal_control");
    assert!(
        control_seq > spawn_seq,
        "the replayed exit (seq {control_seq}) should follow the spawn cursor (seq {spawn_seq})"
    );

    // Kill purges the retained pane; afterwards `resource show` answers a
    // plain miss, not a stale exit facet.
    assert!(server.phux(&["kill", "--yes", &pane]).status.success());
    let deadline = Instant::now() + DEADLINE;
    loop {
        let show = server.phux(&["resource", "show", "--json", &pane]);
        if show.status.code() == Some(1) {
            assert!(show.stdout.is_empty(), "a miss prints no document");
            assert_eq!(last_stderr_json(&show)["error"]["code"], "no_such_target");
            let (gone, out) = server.json(&["resource", "wait", "--json", "--timeout", "5", &pane]);
            assert_eq!(gone["outcome"], "gone", "{gone}");
            assert_eq!(out.status.code(), Some(1));
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the purge never landed: {}",
            String::from_utf8_lossy(&show.stdout)
        );
        std::thread::sleep(POLL);
    }
}

/// `phux watch --json --after CURSOR --until EVENT --timeout 10 PANE`: a
/// bounded cursor replay that stops at the first `EVENT`.
fn watch_after_until(server: &Server, cursor: &str, until: &str, pane: &str) -> Output {
    server.phux(&[
        "watch",
        "--json",
        "--after",
        cursor,
        "--until",
        until,
        "--timeout",
        "10",
        pane,
    ])
}

fn ndjson_event(out: &Output, event: &str) -> Option<Value> {
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("NDJSON line"))
        .find(|line| line["event"] == event)
}
