//! A keeper of its own with disposable state, and the CLI that talks to it.

#![allow(unreachable_pub, reason = "shared by sibling integration-test crates")]
#![allow(clippy::unwrap_used, clippy::panic, reason = "test harness")]

use super::{common, runner};
use serde_json::Value;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

pub struct CliStore {
    pub root: tempfile::TempDir,
    pub keeper: Child,
}

pub fn command(root: &Path, pane: &str) -> Command {
    let mut cmd = common::phux_cmd(runner::phux_bin());
    cmd.env("HOME", root)
        .env("XDG_STATE_HOME", root.join("state"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_RUNTIME_DIR", root.join("run"))
        .env("PHUX_PROFILE", "lease-test")
        .env("PHUX_AGENT_ADDRESS", pane)
        .env("USER", "same-user");
    cmd
}

impl CliStore {
    pub fn new() -> Self {
        let root = tempfile::Builder::new()
            .prefix("phux-claims-")
            .tempdir_in("/tmp")
            .unwrap();
        let keeper = command(root.path(), "@749")
            .args(["keeper", "--idle-exit", "60"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        // Own the Child before any readiness check can fail or panic.
        let mut fixture = Self { root, keeper };
        let endpoint = phux_work::Endpoint::new(
            &fixture.root.path().join("state/phux-lease-test"),
            &fixture.root.path().join("run/phux-lease-test"),
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        while std::os::unix::net::UnixStream::connect(&endpoint.socket).is_err() {
            assert!(fixture.keeper.try_wait().unwrap().is_none());
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        fixture
    }

    pub fn run(&self, pane: &str, args: &[&str]) -> Output {
        command(self.root.path(), pane).args(args).output().unwrap()
    }
    pub fn json(&self, pane: &str, args: &[&str], code: i32) -> Value {
        json_document(&self.run(pane, args), code)
    }
}

pub fn json_document(out: &Output, code: i32) -> Value {
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(code), "{stderr}");
    let bytes = if out.stdout.is_empty() {
        &out.stderr
    } else {
        &out.stdout
    };
    serde_json::from_slice(bytes).unwrap_or_else(|err| {
        let stdout = String::from_utf8_lossy(&out.stdout);
        panic!("invalid CLI JSON: {err}; stdout={stdout}; stderr={stderr}")
    })
}
impl Drop for CliStore {
    fn drop(&mut self) {
        // This is our exact spawned Child, never an inferred PID or an installed server.
        let _ = self.keeper.kill();
        let _ = self.keeper.wait();
    }
}
