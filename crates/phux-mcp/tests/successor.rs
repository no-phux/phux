//! The real `phux-mcp` beside a `phux` that is newer than it.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::time::Duration;

use phux_client::testkit::{ScriptSpec, ScriptedServer};
use phux_protocol::wire::frame::ErrorCode;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

const DEADLINE: Duration = Duration::from_secs(30);

fn write_script(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// An install that was only half replaced: `phux` is 2.0, and the `phux-mcp`
/// it finds is this build. Each call used to start one more of them for ever.
#[tokio::test]
async fn a_half_updated_install_starts_one_successor_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let adapter = ["CARGO_BIN_EXE_phux-mcp", "NEXTEST_BIN_EXE_phux-mcp"]
        .into_iter()
        .find_map(std::env::var_os)
        .unwrap();
    let old = dir.path().join("phux-mcp");
    std::fs::copy(adapter, &old).unwrap();
    let starts = dir.path().join("starts");
    write_script(
        &dir.path().join("phux"),
        &format!(
            "if [ \"$1\" = runtime-info ]; then echo '{{\"protocol\":{{\"major\":2}}}}'; exit; fi\n\
             echo start >> '{}'\nexec '{}'\n",
            starts.display(),
            old.display(),
        ),
    );
    let socket = dir.path().join("phux.sock");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    tokio::spawn(async move {
        loop {
            let refusal = "incompatible protocol: client offered 1.4.0, server requires 2.x; no";
            let spec = ScriptSpec::new().refuse_hello(ErrorCode::VersionIncompatible, refusal);
            ScriptedServer::accept(&listener, spec).await;
        }
    });

    let mut child = tokio::process::Command::new(&old)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", dir.path())
        .env("XDG_STATE_HOME", dir.path())
        .env("XDG_CONFIG_HOME", dir.path())
        .env("XDG_RUNTIME_DIR", dir.path())
        .env("PHUX_SOCKET", &socket)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut texts = Vec::new();
    for id in 0..6 {
        let call = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": "phux_ls", "arguments": {}}});
        input
            .write_all(format!("{call}\n").as_bytes())
            .await
            .unwrap();
        loop {
            let line = tokio::time::timeout(DEADLINE, output.next_line())
                .await
                .unwrap_or_else(|_| panic!("call {id} was never answered; so far {texts:?}"))
                .unwrap()
                .expect("still serving");
            let answer: Value = serde_json::from_str(&line).unwrap();
            if answer["id"] == id {
                texts.push(answer.to_string());
                break;
            }
        }
    }
    assert!(texts[0].contains("phux_updated"), "{}", texts[0]);
    for text in &texts[1..] {
        assert!(text.contains("the installed phux is incomplete"), "{text}");
        assert!(text.contains("reinstall phux"), "{text}");
    }
    let starts = std::fs::read_to_string(starts).unwrap();
    assert_eq!(starts.lines().count(), 1, "one successor, not one per call");
}
