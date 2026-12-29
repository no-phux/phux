//! Real CLI mail delivery, using an owned keeper and disposable state only.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
#[path = "common/cli_store.rs"]
mod cli_store;
#[path = "common/ambient.rs"]
mod common;
#[path = "common/runner.rs"]
mod runner;

use cli_store::{CliStore, command};
use serde_json::Value;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

fn send_mail(cli: &CliStore, to: &str, body: &str) -> Value {
    cli.json("@749", &mail_send(to, "pr-1", body, &["--json"]), 0)
}

#[test]
fn a_leased_wait_can_be_returned_and_its_confirmation_is_idempotent() {
    let cli = CliStore::new();
    let id = send_mail(&cli, "@730", "try again")["mail"]["id"].clone();
    let wait = ["mail", "wait", "--timeout", "0", "--lease", "--json"];
    let first = cli.json("@730", &wait, 0);
    assert_eq!(first["mail"][0]["id"], id);
    assert_eq!(cli.json("@730", &wait, 0)["mail"], serde_json::json!([]));
    let receipt = first["receipt"].as_str().unwrap();
    let released = cli.json(
        "@730",
        &["mail", "settle", receipt, "--release", "--json"],
        0,
    );
    assert_eq!(released["settled"], 1);
    let second = cli.json("@730", &wait, 0);
    assert_eq!(second["mail"][0]["id"], id);
    let receipt = second["receipt"].as_str().unwrap();
    let confirm = ["mail", "settle", receipt, "--json"];
    assert_eq!(cli.json("@730", &confirm, 0)["settled"], 1);
    assert_eq!(cli.json("@730", &confirm, 0)["settled"], 0);
    assert_eq!(cli.json("@730", &wait, 0)["mail"], serde_json::json!([]));
    assert_eq!(
        cli.json("@730", &["mail", "read", "--peek", "--json"], 0)["mail"][0]["id"],
        id
    );
}

fn mail_send<'a>(to: &'a str, thread: &'a str, body: &'a str, extra: &[&'a str]) -> Vec<&'a str> {
    [&["mail", "send", to, "-t", thread, "-m", body][..], extra].concat()
}

#[test]
fn mail_durable_ids_replay_across_cli_invocations_and_conflicts_keep_recovery() {
    let store = CliStore::new();
    let key = "12345678123456781234567812345678";
    let send = |body, extra: &[&'static str]| {
        mail_send(
            "@730",
            "retry",
            body,
            &[&["--operation-id", key][..], extra].concat(),
        )
    };
    let args = send("once", &["--json"]);
    let first = store.json("@749", &args, 0);
    let replay = store.json("@749", &args, 0);
    assert_eq!(first["operation_id"], key);
    assert_eq!(first["scope"]["kind"], "work_store");
    assert_eq!(first["replayed"], false);
    assert_eq!(replay["replayed"], true);
    assert_eq!(first["mail"]["id"], replay["mail"]["id"]);
    let read = store.json("@730", &["mail", "read", "--all", "--peek", "--json"], 0);
    assert_eq!(read["mail"].as_array().unwrap().len(), 1);
    let conflict = store.json("@749", &send("changed", &["--json"]), 1);
    assert_eq!(conflict["error"]["code"], "mission_operation_conflict");
    assert_eq!(conflict["error"]["recovery"]["operation_id"], key);
    assert_eq!(conflict["error"]["recovery"]["scope"]["kind"], "work_store");
    let human = store.run("@749", &send("changed", &[]));
    assert_eq!(human.status.code(), Some(1));
    assert!(human.stdout.is_empty());
    let diagnostic = String::from_utf8_lossy(&human.stderr);
    assert!(
        diagnostic.contains("work-store operation id:"),
        "{diagnostic}"
    );
    assert!(diagnostic.contains(key), "{diagnostic}");
    let invalid = mail_send("@730", "retry", "bad", &["--operation-id", "bad", "--json"]);
    let invalid = store.json("@749", &invalid, 2);
    assert_eq!(invalid["error"]["code"], "usage_error");
}

#[test]
fn hook_context_prints_one_hook_reply_or_nothing() {
    let cli = CliStore::new();
    let hook = |event: &str| {
        let out = cli.run("@730", &["mail", "hook-context", "--event", event]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    assert_eq!(hook("PostToolUse"), "", "no mail, no reply");
    send_mail(&cli, "@730", "first");
    let context: Value = serde_json::from_str(&hook("PostToolUse")).unwrap();
    assert_eq!(
        context["hookSpecificOutput"]["hookEventName"],
        "PostToolUse"
    );
    let text = context["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(text.contains("first"), "{text}");
    assert_eq!(hook("Stop"), "", "taken once");
    send_mail(&cli, "@730", "second");
    let stop: Value = serde_json::from_str(&hook("Stop")).unwrap();
    assert_eq!(stop["decision"], "block");
    assert!(stop["reason"].as_str().unwrap().contains("second"));
}

#[test]
fn mail_that_cannot_be_handed_over_is_released_for_the_next_wait() {
    let cli = CliStore::new();
    send_mail(&cli, "@730", "keep me");
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let lost = command(cli.root.path(), "@730")
        .args(["mail", "wait", "--timeout", "0", "--json"])
        .stdout(writer)
        .output()
        .unwrap();
    assert_eq!(lost.status.code(), Some(1), "the reader was gone");
    let wait = ["mail", "wait", "--timeout", "0", "--json"];
    let taken = cli.json("@730", &wait, 0);
    assert_eq!(taken["mail"][0]["body"], "keep me", "released, then taken");
    let id = taken["mail"][0]["id"].as_str().unwrap().to_owned();
    let released = cli.json("@730", &["mail", "release", &id, "--json"], 0);
    assert_eq!(released["released"], 1);
    assert_eq!(cli.json("@730", &wait, 0)["mail"][0]["body"], "keep me");
}

#[test]
fn a_wait_bound_to_stdin_ends_with_its_caller_and_takes_nothing() {
    let cli = CliStore::new();
    let mut waiter = command(cli.root.path(), "@730")
        .args([
            "mail",
            "wait",
            "--timeout",
            "60",
            "--until-stdin-closes",
            "--json",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    drop(waiter.stdin.take());
    let started = Instant::now();
    let status = waiter.wait().unwrap();
    assert!(!status.success(), "abandoned, not answered");
    assert!(started.elapsed() < Duration::from_secs(10));
    send_mail(&cli, "@730", "for the live waiter");
    let taken = cli.json("@730", &["mail", "wait", "--timeout", "0", "--json"], 0);
    assert_eq!(taken["mail"][0]["body"], "for the live waiter");
}

/// A machine that this host dials is a `[[satellites]]` entry, and reads its
/// own mail; only one that joined reads the mail of this host.
#[test]
fn mail_to_a_machine_that_did_not_join_is_refused_and_not_kept() {
    let cli = CliStore::new();
    let config = cli.root.path().join("config/phux-lease-test");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("config.toml"),
        "[[satellites]]\nname = \"edge\"\nendpoint = \"ssh://edge\"\n",
    )
    .unwrap();
    for to in ["edge/worker", "hub/worker"] {
        send_refused(&cli, to);
        let said = cli.run("@749", &mail_send(to, "pr-1", "hi", &[]));
        assert_eq!(said.status.code(), Some(1));
        assert!(said.stdout.is_empty(), "nothing was sent");
        let hint = String::from_utf8_lossy(&said.stderr);
        assert!(hint.contains("phux host join --mail-only"), "{hint}");
    }
    // Not to the one here either, when another cannot have it.
    let both = ["mail", "send", "@730", "edge/worker", "-t", "a", "-m", "hi"];
    assert_eq!(cli.run("@749", &both).status.code(), Some(1));
    for reader in ["edge/worker", "worker", "@730"] {
        let read = cli.json(reader, &["mail", "read", "--all", "--json"], 0);
        assert_eq!(read["mail"], serde_json::json!([]), "{reader}");
    }

    join(cli.root.path(), "edge");
    for to in ["edge/worker", "hub/worker"] {
        send_mail(&cli, to, "hi");
    }
    send_refused(&cli, "egde/worker");
}

fn send_refused(cli: &CliStore, to: &str) {
    let refused = cli.json("@749", &mail_send(to, "pr-1", "hi", &["--json"]), 1);
    assert_eq!(refused["error"]["code"], "mail_not_joined", "{refused}");
}

/// Enroll `name` as `phux host ticket` and `phux host join` do.
fn join(root: &Path, name: &str) {
    use phux_server::workload::{WorkloadPaths, tickets};
    let state = root.join("state/phux-lease-test");
    let paths = WorkloadPaths::with_overrides(
        Some(state.join("workload-ca.pem")),
        Some(state.join("workload-ca.key")),
        Some(state.join("workload-keys")),
    );
    let tickets = tickets::tickets_path(&paths.registry);
    let ticket = tickets::mint_satellite_ticket(&tickets, name, 3600, 600).unwrap();
    let key = rcgen::KeyPair::generate().unwrap();
    let csr = rcgen::CertificateParams::new(vec!["client".to_owned()])
        .unwrap()
        .serialize_request(&key)
        .unwrap();
    let secret = hex::decode(&ticket.secret_hex).unwrap();
    tickets::enroll_with_ticket(&paths, &secret, csr.der()).unwrap();
}
