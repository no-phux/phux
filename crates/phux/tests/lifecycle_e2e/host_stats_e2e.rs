//! The host-stats plugin against a real server: its startup sidecar
//! publishes `phux.host-stats/v1`, and its history survives a restart.

use crate::common;

use std::path::Path;
use std::time::Duration;

use serde_json::Value;
use tempfile::TempDir;

use crate::hermetic::{phux_with, prepare_dirs, start_server};

const DEADLINE: Duration = Duration::from_secs(30);

fn phux(dir: &Path, args: &[&str]) -> common::Out {
    phux_with(
        dir,
        args,
        b"",
        &[
            ("XDG_DATA_HOME", dir.join("data").to_str().unwrap()),
            ("PHUX_BIN", crate::runner::phux_bin()),
        ],
    )
    .into()
}

fn start(dir: &Path) -> crate::hermetic::Server {
    start_server(
        dir,
        &[],
        &[
            ("PHUX_BIN", crate::runner::phux_bin()),
            ("XDG_DATA_HOME", dir.join("data").to_str().unwrap()),
        ],
    )
}

fn stored(socket: &Path) -> Option<Value> {
    let bytes = common::runtime().block_on(async {
        let mut conn = phux_client::attach::connection::Connection::connect(socket)
            .await
            .ok()?;
        phux_client::global_metadata::read(&mut conn, &["phux.host-stats/v1"])
            .await
            .ok()?
            .pop()
            .flatten()
    })?;
    Some(serde_json::from_slice(&bytes).expect("JSON"))
}

/// Samples in the saved ring: the plugin's state file for this socket,
/// somewhere under the profile's state directory.
fn saved_samples(dir: &Path) -> usize {
    fn walk(dir: &Path) -> Option<usize> {
        for entry in std::fs::read_dir(dir).ok()?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if let Some(found) = walk(&path) {
                    return Some(found);
                }
            } else if path.to_string_lossy().ends_with("_s_sock.json") {
                let ring: Value = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
                return Some(ring["samples"].as_array()?.len());
            }
        }
        None
    }
    walk(&dir.join("state")).unwrap_or(0)
}

fn until<T>(what: &str, ready: impl FnMut() -> Option<T>) -> T {
    common::until(DEADLINE, ready).unwrap_or_else(|| panic!("never: {what}"))
}

#[test]
#[ignore = "spawns a real server; runs in the e2e lane"]
fn sidecar_publishes_and_keeps_history_across_a_restart() {
    let dir = TempDir::new().expect("tempdir");
    prepare_dirs(dir.path());
    std::fs::write(
        dir.path().join("config/phux/config.toml"),
        "[builtin-plugins]\nhost-stats = true\n",
    )
    .unwrap();
    let socket = dir.path().join("s.sock");
    let sock = socket.to_str().expect("utf-8 path");
    let server = start(dir.path());

    let doc = until("the first sample", || stored(&socket));
    assert_eq!(doc["v"], 1, "{doc}");
    assert!(!doc["host"].as_str().unwrap().is_empty(), "{doc}");
    assert_eq!(
        doc["latest"]["load"].as_array().map(Vec::len),
        Some(3),
        "{doc}"
    );
    assert!(doc["latest"]["cores"].as_u64().unwrap() >= 1, "{doc}");
    assert_eq!(doc["latest"]["agents"], 0, "{doc}");
    assert_eq!(doc["series"]["load1"].as_array().unwrap().len(), 120);
    assert_eq!(saved_samples(dir.path()), 1);

    // A fresh sample counts a pane that carries an agent record.
    let created = until("a pane", || {
        let out = phux(
            dir.path(),
            &[
                "--socket", sock, "new", "--json", "-s", "a", "--", "/bin/sh", "-c", "sleep 60",
            ],
        );
        out.success().then(|| out.json())
    });
    let pane = format!("@{}", created["terminal_id"].as_u64().unwrap());
    phux(
        dir.path(),
        &[
            "--socket", sock, "agent", "set", "--name", "fox", "--kind", "claude", "--state",
            "working", &pane,
        ],
    )
    .ok();
    let fresh = phux(
        dir.path(),
        &["--socket", sock, "host-stats-worker", "--json"],
    )
    .json();
    assert_eq!(fresh["latest"]["agents"], 1, "{fresh}");

    phux(dir.path(), &["--socket", sock, "kill", "--server"]).ok();
    drop(server);
    let server = start(dir.path());
    until("a second sample after the restart", || {
        (saved_samples(dir.path()) >= 2).then_some(())
    });
    phux(dir.path(), &["--socket", sock, "kill", "--server"]).ok();
    drop(server);
}
