//! `phux spawn --idempotency-key`, run as its own `phux` subprocess against a
//! real PTY-backed `phux server`.

use crate::common;

use std::path::Path;
use std::process::{Output, Stdio};

use serde_json::Value;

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
}

impl Server {
    fn terminal_count(&self) -> usize {
        let (listing, _) = self.json(&["ls", "--json"]);
        listing["blocks"].as_array().expect("blocks").len()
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

/// The key was used for something else, and says so.
fn assert_used_already(out: &Output) {
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(out.stdout.is_empty(), "a refusal prints no document");
    let error = last_stderr_json(out);
    assert_eq!(error["error"]["code"], "outcome_unknown", "{error}");
    assert_eq!(error["error"]["cause_code"], "operation_reused", "{error}");
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn spawn_with_a_key_reused_for_another_command_spawns_nothing() {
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
    assert_used_already(&conflict);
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
    let reused = server.phux(&["new", "-s", "beta", "--json", "--idempotency-key", KEY]);
    assert_used_already(&reused);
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
