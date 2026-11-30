//! `phux forward -L ... -L ...` against a real server.

#![allow(clippy::expect_used, reason = "tests")]
#![allow(clippy::panic, reason = "tests")]

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::process::Stdio;
use std::time::Duration;

use crate::common;

/// A target on the server's loopback that greets every connection with `name`.
fn target(name: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("target");
    let port = listener.local_addr().expect("addr").port();
    std::thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            let _ = (&stream).write_all(name.as_bytes());
        }
    });
    port
}

/// Every `-L` is served, not only the last, with nothing but the two lines
/// that say so.
#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn every_forward_is_served() {
    let server = common::ServerGuard::builder("fwd").start();
    let specs = [target("first"), target("second")].map(|port| format!("0:127.0.0.1:{port}"));
    let mut child = common::ServerProcess::from_child(
        server
            .cmd(&["forward", "-L", &specs[0], "-L", &specs[1]])
            .env_remove("RUST_LOG")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn forward"),
        std::path::PathBuf::new(),
    );
    let stdout = child.child_mut().stdout.take().expect("stdout");
    let mut lines = BufReader::new(stdout).lines();
    for greeting in ["first", "second"] {
        let line = lines.next().expect("a forward").expect("read");
        let here = line.split_whitespace().nth(1).expect("the local address");
        let mut stream = TcpStream::connect(here).unwrap_or_else(|err| panic!("{line}: {err}"));
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("timeout");
        let mut got = String::new();
        stream.read_to_string(&mut got).expect("forwarded bytes");
        assert_eq!(got, greeting, "{line}");
    }
    let _ = child.child_mut().kill();
    let mut stderr = String::new();
    if let Some(mut pipe) = child.child_mut().stderr.take() {
        let _ = pipe.read_to_string(&mut stderr);
    }
    assert!(!stderr.contains("INFO"), "{stderr}");
}

/// `-R` through the CLI: the server's port reaches a target here, another
/// `phux forward ls --json` lists it, and `phux forward close` ends the run.
#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_reverse_forward_is_listed_and_closed_from_another_client() {
    let server = common::ServerGuard::builder("fwd-r").start();
    let spec = format!("0:127.0.0.1:{}", target("here"));
    let mut child = common::ServerProcess::from_child(
        server
            .cmd(&["forward", "-R", &spec])
            .env_remove("RUST_LOG")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn forward -R"),
        std::path::PathBuf::new(),
    );
    let stdout = child.child_mut().stdout.take().expect("stdout");
    let line = BufReader::new(stdout)
        .lines()
        .next()
        .expect("a forward")
        .expect("read");
    // "Forwarding 127.0.0.1:PORT on the server to ...": the server's port.
    let there = line.split_whitespace().nth(1).expect("the server address");
    let mut stream = TcpStream::connect(there).unwrap_or_else(|err| panic!("{line}: {err}"));
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("timeout");
    let mut got = String::new();
    stream.read_to_string(&mut got).expect("forwarded bytes");
    assert_eq!(got, "here", "{line}");

    let listed = server
        .cmd(&["forward", "ls", "--json"])
        .output()
        .expect("forward ls");
    assert!(listed.status.success(), "{listed:?}");
    let doc: serde_json::Value = serde_json::from_slice(&listed.stdout).expect("json");
    assert_eq!(doc["schema_version"], 1);
    let listeners = doc["listeners"].as_array().expect("listeners");
    assert_eq!(listeners.len(), 1, "{doc}");
    assert_eq!(listeners[0]["direction"], "remote");
    let port = there.rsplit(':').next().expect("port");
    assert_eq!(listeners[0]["listen_port"].to_string(), port);
    let id = listeners[0]["id"].to_string();

    let closed = server
        .cmd(&["forward", "close", &id])
        .output()
        .expect("forward close");
    assert!(closed.status.success(), "{closed:?}");
    // The `-R` run hears it and, with nothing left to serve, ends cleanly.
    let status = child.child_mut().wait().expect("forward -R ends");
    assert!(status.success(), "{status:?}");
    let again = server
        .cmd(&["forward", "close", &id])
        .output()
        .expect("forward close again");
    assert_eq!(again.status.code(), Some(1), "{again:?}");
}

/// `-L` and `-R` in one run, both listed; a `-R` another client closed is not
/// listened on again after the reconnect `phux upgrade` forces, and the one
/// left is.
#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_closed_reverse_forward_stays_closed_across_a_reconnect() {
    let server = common::ServerGuard::builder("fwd-rr").start();
    let here = target("here");
    let mut child = common::ServerProcess::from_child(
        server
            .cmd(&[
                "forward",
                "-L",
                &format!("0:127.0.0.1:{}", target("there")),
                "-R",
                &format!("0:127.0.0.1:{here}"),
                "-R",
                &format!("0:127.0.0.1:{here}"),
            ])
            .env_remove("RUST_LOG")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn forward -L -R -R"),
        std::path::PathBuf::new(),
    );
    let stdout = child.child_mut().stdout.take().expect("stdout");
    let mut lines = BufReader::new(stdout).lines();
    for _ in 0..3 {
        lines.next().expect("a forward").expect("read");
    }
    let remote_ids = |server: &common::ServerGuard| -> Vec<(String, String)> {
        let doc = server.json(&["forward", "ls", "--json"]);
        doc["listeners"]
            .as_array()
            .expect("listeners")
            .iter()
            .map(|l| (l["direction"].to_string(), l["listen_port"].to_string()))
            .collect()
    };
    let listed = remote_ids(&server);
    assert_eq!(listed.len(), 3, "{listed:?}");
    assert_eq!(listed.iter().filter(|(d, _)| d == "\"local\"").count(), 1);

    let doc = server.json(&["forward", "ls", "--json"]);
    let closed = doc["listeners"]
        .as_array()
        .expect("listeners")
        .iter()
        .find(|l| l["direction"] == "remote")
        .expect("a remote listener")
        .clone();
    let closed_port = closed["listen_port"].to_string();
    let (code, _, stderr) = server.run(&["forward", "close", &closed["id"].to_string()]);
    assert_eq!(code, 0, "{stderr}");

    let (code, _, stderr) = server.run(&["upgrade"]);
    assert_eq!(code, 0, "{stderr}");
    // After the reconnect: the -L and the other -R again, never the closed one.
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let listed = remote_ids(&server);
        if listed.len() == 2 {
            assert!(
                listed.iter().all(|(_, port)| *port != closed_port),
                "{listed:?}"
            );
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{listed:?}");
        std::thread::yield_now();
    }
    let _ = child.child_mut().kill();
}
