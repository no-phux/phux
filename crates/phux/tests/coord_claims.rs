//! Real CLI lease receipts, using an owned keeper and disposable state only.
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

use cli_store::{CliStore, command, json_document};
use serde_json::Value;
use std::path::Path;
use std::time::{Duration, Instant};

/// A real pre-fix wire shape: typed payload decoding happens before its bare
/// package-version check. These requests must never reach legacy dispatch.
#[derive(serde::Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
#[allow(
    dead_code,
    reason = "validate legacy wire fields without executing legacy mutations"
)]
enum LegacyRequest {
    List {
        repo: Option<String>,
        archived: bool,
    },
    TakeClaim(phux_work::TakeClaim),
    ReleaseClaim {
        holder: String,
        paths: Vec<String>,
    },
}

struct LegacyCli {
    root: tempfile::TempDir,
    endpoint: phux_work::Endpoint,
    legacy: Option<std::thread::JoinHandle<Vec<String>>>,
    fence: u64,
}

impl LegacyCli {
    fn new() -> Self {
        let root = tempfile::Builder::new()
            .prefix("phux-legacy-")
            .tempdir_in("/tmp")
            .unwrap();
        let endpoint = phux_work::Endpoint::new(
            &root.path().join("state/phux-lease-test"),
            &root.path().join("run/phux-lease-test"),
        );
        let mut store = phux_work::Store::open(&endpoint.store).unwrap();
        let phux_work::ClaimOutcome::Granted(held) = store
            .take_claim(&phux_work::TakeClaim {
                holder: "@749".into(),
                paths: vec!["/workspace/a".into()],
                exclusive: true,
                ttl_secs: 600,
                note: "persist across keeper upgrade".into(),
            })
            .unwrap()
        else {
            panic!("initial lease")
        };
        let fence = held[0].fence;
        drop(store);
        std::fs::create_dir_all(endpoint.socket.parent().unwrap()).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(&endpoint.socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let socket = endpoint.socket.clone();
        let legacy = Some(std::thread::spawn(move || serve_legacy(&listener, &socket)));
        Self {
            root,
            endpoint,
            legacy,
            fence,
        }
    }
    fn json(&self, args: &[&str], code: i32) -> Value {
        let out = command(self.root.path(), "@749")
            .env("PHUX_WORK_IDLE_EXIT_SECS", "1")
            .args(args)
            .output()
            .unwrap();
        json_document(&out, code)
    }
}

impl Drop for LegacyCli {
    fn drop(&mut self) {
        retire_private_keeper(&self.endpoint);
        if let Some(legacy) = self.legacy.take() {
            let _ = legacy.join();
        }
    }
}

fn serve_legacy(listener: &std::os::unix::net::UnixListener, socket: &Path) -> Vec<String> {
    use std::io::{BufRead as _, Write as _};
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut seen = Vec::new();
    while Instant::now() < deadline {
        let Ok((mut stream, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        };
        // An accepted socket inherits the listener's O_NONBLOCK on macOS,
        // where the read timeout below does nothing and a slow client's
        // read fails with WouldBlock.
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let mut line = String::new();
        std::io::BufReader::new(&stream)
            .read_line(&mut line)
            .unwrap();
        let envelope: Value = serde_json::from_str(&line).unwrap();
        seen.push(envelope["request"]["op"].as_str().unwrap().into());
        if serde_json::from_value::<LegacyRequest>(envelope["request"].clone()).is_err() {
            writeln!(stream, "{}", serde_json::json!({"result": "fault", "value": {"kind": "bad_request", "message": "legacy typed parser rejected operation"}})).unwrap();
            continue;
        }
        assert_ne!(envelope["build"], env!("CARGO_PKG_VERSION"));
        // Remove only the listener we own, before replying; never unlink a
        // replacement keeper's socket after it starts.
        std::fs::remove_file(socket).unwrap();
        writeln!(stream, "{}", serde_json::json!({"result": "fault", "value": {"kind": "stale", "keeper": env!("CARGO_PKG_VERSION")}})).unwrap();
        return seen;
    }
    let _ = std::fs::remove_file(socket);
    seen
}

fn retire_private_keeper(endpoint: &phux_work::Endpoint) -> bool {
    use std::io::{BufRead as _, Write as _};
    if let Ok(mut stream) = std::os::unix::net::UnixStream::connect(&endpoint.socket) {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
        let _ = writeln!(
            stream,
            "{}",
            serde_json::json!({"build": "isolated-test-finished", "request": {"op": "list", "repo": null, "archived": false}})
        );
        let _ = std::io::BufReader::new(stream).read_line(&mut String::new());
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while endpoint.socket.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    !endpoint.socket.exists()
}

#[test]
fn same_package_legacy_keeper_upgrades_before_the_first_lease_operation() {
    for verb in ["take", "renew", "release"] {
        let mut cli = LegacyCli::new();
        let fence = cli.fence.to_string();
        let args = match verb {
            "take" => vec!["claim", "take", "/workspace/a", "--json"],
            "renew" => vec!["claim", "renew", &fence, "--ttl", "1200", "--json"],
            _ => vec!["claim", "release", &fence, "--json"],
        };
        let doc = cli.json(&args, i32::from(verb == "take"));
        match verb {
            "take" => assert_eq!(doc["claim"]["outcome"], "conflict"),
            "renew" => assert_eq!(doc["claims"][0]["fence"], cli.fence),
            _ => assert_eq!(doc["released"], 1),
        }
        let seen = cli.legacy.take().unwrap().join().unwrap();
        let expected = if verb == "take" {
            vec!["take_claim"]
        } else if verb == "renew" {
            vec!["renew_claim", "list"]
        } else {
            vec!["release_claim", "list"]
        };
        assert_eq!(seen, expected);
        assert!(retire_private_keeper(&cli.endpoint));
    }
}

#[test]
fn actual_cli_keeps_native_identity_and_fences_the_whole_lease() {
    let cli = CliStore::new();
    let take = [
        "claim",
        "take",
        "/workspace/a",
        "/workspace/b",
        "--ttl",
        "600",
        "--json",
    ];
    let first = cli.json("@749", &take, 0);
    assert_eq!(first["holder"], "@749");
    let fence = first["claim"]["claims"][0]["fence"].as_u64().unwrap();
    assert_eq!(first["claim"]["claims"][1]["fence"], fence);
    let receipt = fence.to_string();
    let other = cli.json("@730", &take, 1);
    assert_eq!(other["holder"], "@730");
    assert_eq!(other["claim"]["outcome"], "conflict");
    assert_eq!(cli.json("@749", &take, 1)["claim"]["outcome"], "conflict");
    let renewed = cli.json(
        "@749",
        &["claim", "renew", &receipt, "--ttl", "1200", "--json"],
        0,
    );
    assert_eq!(renewed["holder"], "@749");
    assert_eq!(renewed["claims"].as_array().unwrap().len(), 2);
    let foreign = cli.json("@730", &["claim", "renew", &receipt, "--json"], 1);
    assert_eq!(foreign["error"]["code"], "claim_not_found");
    assert_eq!(
        cli.json("@730", &["claim", "release", &receipt, "--json"], 0)["released"],
        0
    );
    assert_eq!(
        cli.json("@749", &["claim", "release", &receipt, "--json"], 0)["released"],
        2
    );
    let next = cli.json("@749", &take, 0);
    assert!(next["claim"]["claims"][0]["fence"].as_u64().unwrap() > fence);
    assert_eq!(
        cli.json("@749", &["claim", "release", &receipt, "--json"], 0)["released"],
        0
    );
    assert_eq!(
        cli.json("@749", &["claim", "renew", &receipt, "--json"], 1)["error"]["code"],
        "claim_not_found"
    );
    assert_eq!(
        cli.json("@749", &["claim", "list", "--json"], 0)["claims"],
        next["claim"]["claims"]
    );
    assert_eq!(
        cli.json("@730", &["mail", "read", "--peek", "--json"], 0)["reader"],
        "@730"
    );
}

#[test]
fn unsafe_release_forms_and_malformed_native_context_fail_closed() {
    let cli = CliStore::new();
    let first = cli.json("@749", &["claim", "take", "/workspace/a", "--json"], 0);
    for args in [
        vec!["claim", "release", "--json"],
        vec!["claim", "release", "/workspace/a", "--json"],
        vec!["claim", "release", "0", "--json"],
    ] {
        assert!(!cli.run("@749", &args).status.success(), "{args:?}");
    }
    // A pane id that is none names no holder.
    let mut malformed = command(cli.root.path(), "");
    malformed.env("PHUX_TERMINAL_ID", "not-a-pane").args([
        "claim",
        "take",
        "/workspace/elsewhere",
        "--json",
    ]);
    let refused = json_document(&malformed.output().unwrap(), 2);
    assert_eq!(refused["error"]["code"], "usage_error", "{refused}");
    assert_eq!(
        cli.json("@749", &["claim", "list", "--json"], 0)["claims"],
        first["claim"]["claims"]
    );
}

/// The keeper of a state folder that was deleted must not take what is said
/// next, for nobody would read it again.
#[test]
fn a_claim_after_the_state_was_deleted_is_in_the_new_store() {
    let mut cli = CliStore::new();
    let state = cli.root.path().join("state/phux-lease-test");
    cli.json("@749", &["claim", "list", "--json"], 0);
    std::fs::remove_dir_all(&state).unwrap();
    let take = ["claim", "take", "/workspace/a", "--json"];
    cli.json("@749", &take, 0);
    assert!(phux_work::store_path(&state).exists());
    assert_eq!(cli.json("@750", &take, 1)["claim"]["outcome"], "conflict");
    assert!(cli.keeper.wait().unwrap().success(), "the first one left");
}
