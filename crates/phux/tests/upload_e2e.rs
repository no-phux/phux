//! Upload consumers exercised as real CLI and MCP processes on disposable
//! servers. The `#[ignore]`d cases run in `just e2e`.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "tests"
)]
mod common;
#[path = "common/listeners.rs"]
mod listeners;
#[path = "common/runner.rs"]
mod runner;

use std::io::{Read as _, Write as _};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use common::ServerGuard;
use serde_json::Value;

#[test]
fn malformed_upload_arguments_do_not_connect_or_read() {
    for options in [
        vec!["--timeout", "0"],
        vec!["--timeout", "3601"],
        vec!["--timeout", "no"],
        vec!["--extension", "../bad"],
        vec!["--extension", ""],
        vec!["--extension", "abcdefghijklmnopq"],
        vec!["--remote", "mini"],
        vec!["--bogus"],
    ] {
        let out = common::reject_before_connect(
            "upload",
            &["@1", "/nonexistent/upload-source", "--json"],
            &options,
        );
        assert!(out.stdout.is_empty());
        let err = &out.stderr;
        assert!(
            !err.contains("could not read upload file"),
            "read before validation: {err}"
        );
    }
}

#[test]
#[ignore = "spawns a real private server; runs in the e2e lane"]
fn upload_retains_multichunk_and_empty_files_without_attaching() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("uploads");
    // Silent: a shell's prompt would mark the pane unseen between the listings.
    let server = ServerGuard::builder("upload-retain")
        .seed_command("exec sleep 600")
        .env("PHUX_UPLOAD_DIR", &root)
        .start();
    let source = dir.path().join("local.bin");
    let data = vec![0x5a; phux_protocol::wire::frame::MAX_FILE_UPLOAD_CHUNK + 123];
    std::fs::write(&source, &data).unwrap();
    // Its shell becomes `sleep` a moment after the server is there.
    let is_asleep = || {
        let said = server.success(&["ls", "--json"]);
        let said: Value = serde_json::from_str(&said).unwrap();
        said["blocks"][0]["program"] == "sleep"
    };
    assert!(common::eventually(
        std::time::Duration::from_secs(20),
        is_asleep
    ));
    let before: Value = serde_json::from_str(&server.success(&["ls", "--json"])).unwrap();
    let output = server.success(&[
        "upload",
        "work",
        source.to_str().unwrap(),
        "--extension",
        "mp4",
        "--json",
    ]);
    let doc: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(doc["receipt"]["outcome"], "completed");
    let path = std::path::Path::new(doc["receipt"]["path"].as_str().unwrap());
    assert!(path.starts_with(&root));
    assert_eq!(path.extension().unwrap(), "mp4");
    assert_eq!(std::fs::read(path).unwrap(), data);
    std::fs::write(&source, []).unwrap();
    let path = server.success(&["upload", "work", source.to_str().unwrap()]);
    assert_eq!(std::fs::read(path.trim()).unwrap(), Vec::<u8>::new());
    let huge = dir.path().join("huge.bin");
    std::fs::File::create(&huge)
        .unwrap()
        .set_len(phux_protocol::wire::frame::MAX_FILE_UPLOAD_SIZE + 1)
        .unwrap();
    let (status, output, error) = server.run(&["upload", "work", huge.to_str().unwrap(), "--json"]);
    assert_eq!(status, 1);
    assert!(output.is_empty());
    assert!(error.contains("64 MiB upload limit"));
    let after: Value = serde_json::from_str(&server.success(&["ls", "--json"])).unwrap();
    assert_eq!(before, after);
}

#[test]
#[ignore = "spawns real private servers; runs in the e2e lane"]
fn upload_refused_and_unknown_keep_receipts_and_do_not_retry() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("local.bin");
    std::fs::write(&source, b"bytes").unwrap();
    let root = dir.path().join("refused");
    std::fs::write(&root, b"not a directory").unwrap();
    let server = ServerGuard::builder("upload-refuse")
        .env("PHUX_UPLOAD_DIR", &root)
        .start();
    let (status, output, warning) =
        server.run(&["upload", "work", source.to_str().unwrap(), "--json"]);
    assert_eq!(status, 1, "{warning}");
    let doc: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(doc["receipt"]["outcome"], "refused");
    assert!(doc["receipt"]["path"].is_null());
    assert!(warning.contains("do not blindly retry"));
    let root = dir.path().join("unknown");
    let mut server = ServerGuard::builder("upload-unknown")
        .env("PHUX_UPLOAD_DIR", &root)
        .start();
    server.socket = silent_after(&server.socket, b"bytes");
    let started = std::time::Instant::now();
    let (status, output, warning) = server.run(&[
        "upload",
        "work",
        source.to_str().unwrap(),
        "--timeout",
        "1",
        "--json",
    ]);
    assert_eq!(status, 1, "{warning}");
    assert!(started.elapsed() < std::time::Duration::from_secs(4));
    let doc: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(doc["receipt"]["outcome"], "unknown");
    assert!(doc["receipt"]["path"].is_null());
    assert!(warning.contains("do not blindly retry"));
}

/// A socket in front of `server` that says nothing more once `sent` went
/// through it, so whoever sent that never hears what became of it.
fn silent_after(server: &Path, sent: &'static [u8]) -> PathBuf {
    let socket = server.with_extension("quiet");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = server.to_owned();
    std::thread::spawn(move || {
        for client in listener.incoming().map_while(Result::ok) {
            let server = UnixStream::connect(&server).unwrap();
            let quiet = Arc::new(AtomicBool::new(false));
            let (from, to) = (client.try_clone().unwrap(), server.try_clone().unwrap());
            let is_quiet = Arc::clone(&quiet);
            std::thread::spawn(move || {
                carry(from, to, |part| {
                    if part.windows(sent.len()).any(|part| part == sent) {
                        is_quiet.store(true, Ordering::SeqCst);
                    }
                    true
                });
            });
            std::thread::spawn(move || {
                carry(server, client, |_| !quiet.load(Ordering::SeqCst));
            });
        }
    });
    socket
}

/// What comes from one goes to the other, but for what `passes` refuses.
fn carry(mut from: UnixStream, mut to: UnixStream, mut passes: impl FnMut(&[u8]) -> bool) {
    let mut part = vec![0; 65536];
    while let Ok(len @ 1..) = from.read(&mut part) {
        if passes(&part[..len]) && to.write_all(&part[..len]).is_err() {
            break;
        }
    }
    drop(to.shutdown(Shutdown::Write));
}
