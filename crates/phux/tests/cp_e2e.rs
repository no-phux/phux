//! `phux cp` exercised as a real CLI process on disposable servers.
//! The `#[ignore]`d cases run in `just e2e`.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "tests"
)]
mod common;
#[path = "common/runner.rs"]
mod runner;

use std::fmt::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::ServerGuard;
use serde_json::Value;
use sha2::{Digest, Sha256};

#[test]
fn malformed_cp_arguments_do_not_connect() {
    let socket = "/nonexistent/cp-test.sock";
    for args in [
        vec!["--timeout", "0", "/etc/hostname", "box:"],
        vec!["--timeout", "3601", "/etc/hostname", "box:"],
        vec!["relative", "box:"],
        vec!["mini:relative", "box:"],
        vec!["/etc/hostname", "box:/tmp/out"],
        vec!["/etc/hostname", "/tmp/out"],
        vec!["--bogus", "/etc/hostname", "box:"],
    ] {
        let out = common::phux_cmd(runner::phux_bin())
            .args(["--socket", socket, "cp"])
            .args(args)
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !err.contains("no server"),
            "connected before validation: {err}"
        );
    }
    let out = common::phux_cmd(runner::phux_bin())
        .args(["--socket", socket, "cp", "--json", "relative", "box:"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("usage_error"), "{err}");
}

#[test]
#[ignore = "spawns real private servers; runs in the e2e lane"]
fn cp_copies_hub_to_satellite_and_satellite_to_hub() {
    let dir = tempfile::tempdir().unwrap();
    let hub_root = dir.path().join("hub-uploads");
    let box_root = dir.path().join("box-uploads");
    let from_hub = dir.path().join("from-hub.bin");
    let from_box = dir.path().join("from-box.bin");
    let hub_bytes = vec![0x11; phux_protocol::wire::frame::MAX_FILE_UPLOAD_CHUNK + 64];
    std::fs::write(&from_hub, &hub_bytes).unwrap();
    std::fs::write(&from_box, b"from-box").unwrap();

    let (hub, box_host) = linked("cp-copy", dir.path(), &hub_root, &box_root);
    let host = whoami_host(&hub);

    let to_box = copy_json(&hub, &[from_hub.to_str().unwrap(), "box:", "--json"]);
    assert_eq!(to_box["dst_host"], "box");
    assert_eq!(to_box["bytes"], u64::try_from(hub_bytes.len()).unwrap());
    assert_eq!(to_box["sha256"], sha256_hex(&hub_bytes));
    let box_path = PathBuf::from(to_box["dst_path"].as_str().unwrap());
    assert!(box_path.starts_with(&box_root), "{}", box_path.display());
    assert_eq!(std::fs::read(&box_path).unwrap(), hub_bytes);

    let to_hub = copy_json(
        &hub,
        &[
            &format!("box:{}", from_box.display()),
            &format!("{host}:"),
            "--json",
        ],
    );
    assert_eq!(to_hub["dst_host"], host);
    assert_eq!(to_hub["src"], format!("box:{}", from_box.display()));
    assert_eq!(to_hub["sha256"], sha256_hex(b"from-box"));
    let hub_path = PathBuf::from(to_hub["dst_path"].as_str().unwrap());
    assert!(hub_path.starts_with(&hub_root), "{}", hub_path.display());
    assert_eq!(std::fs::read(&hub_path).unwrap(), b"from-box");
    assert!(box_host.socket.exists());
}

#[test]
#[ignore = "spawns a real private server; runs in the e2e lane"]
fn cp_resumes_from_the_last_acknowledged_offset() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("uploads");
    let source = dir.path().join("resume.bin");
    let bytes = vec![0x5a; phux_protocol::wire::frame::MAX_FILE_UPLOAD_CHUNK + 32];
    std::fs::write(&source, &bytes).unwrap();
    let server = ServerGuard::builder("cp-resume")
        .env("PHUX_UPLOAD_DIR", &root)
        .seed_command("/bin/sleep 600")
        .start();
    let host = whoami_host(&server);
    let trace = dir.path().join("trace");
    let mut cmd = server.cmd(&[
        "cp",
        "--json",
        source.to_str().unwrap(),
        &format!("{host}:"),
    ]);
    cmd.env("PHUX_TEST_CP_FAIL_AFTER_ACKS", "1");
    cmd.env("PHUX_TEST_CP_TRACE", &trace);
    let out = common::Out::of(&mut cmd);
    assert!(out.success(), "stderr={}", out.stderr);
    let doc: Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(doc["sha256"], sha256_hex(&bytes));
    assert_eq!(
        std::fs::read(doc["dst_path"].as_str().unwrap()).unwrap(),
        bytes
    );
    let trace = std::fs::read_to_string(&trace).unwrap();
    let resume = trace
        .lines()
        .find_map(|line| line.strip_prefix("resume "))
        .unwrap_or_else(|| panic!("no resume in {trace}"));
    let offset: u64 = resume.parse().unwrap();
    assert!(offset > 0, "{trace}");
    assert!(
        std::fs::read_dir(&root).unwrap().all(|entry| {
            let name = entry.unwrap().file_name();
            let name = name.to_string_lossy();
            !name.contains(".part")
        }),
        "a resumed copy left a partial"
    );
}

#[test]
#[ignore = "spawns a real private server; runs in the e2e lane"]
fn cp_retries_an_exhausted_upload_chunk_and_leaves_no_partial() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("uploads");
    let source = dir.path().join("once.bin");
    std::fs::write(&source, b"retry-me").unwrap();
    let server = ServerGuard::builder("cp-exhaust-once")
        .env("PHUX_UPLOAD_DIR", &root)
        .env("PHUX_TEST_PUT_EXHAUST", "1")
        .seed_command("/bin/sleep 600")
        .start();
    let host = whoami_host(&server);
    let trace = dir.path().join("once-trace");
    let mut cmd = server.cmd(&[
        "cp",
        "--json",
        source.to_str().unwrap(),
        &format!("{host}:"),
    ]);
    cmd.env("PHUX_TEST_CP_TRACE", &trace);
    let out = common::Out::of(&mut cmd);
    assert!(out.success(), "stderr={}", out.stderr);
    let doc: Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(
        std::fs::read(doc["dst_path"].as_str().unwrap()).unwrap(),
        b"retry-me"
    );
    let trace = std::fs::read_to_string(&trace).unwrap();
    assert!(
        trace.lines().any(|line| line == "backoff"),
        "a busy chunk was not retried: {trace}"
    );
    assert!(
        trace.lines().any(|line| line == "reuse"),
        "a busy retry read the source again: {trace}"
    );
    assert_no_parts(&root);

    let blocked = dir.path().join("blocked-uploads");
    let server = ServerGuard::builder("cp-exhaust-always")
        .env("PHUX_UPLOAD_DIR", &blocked)
        .env("PHUX_TEST_PUT_EXHAUST", "always")
        .seed_command("/bin/sleep 600")
        .start();
    let host = whoami_host(&server);
    let started = Instant::now();
    let (code, stdout, stderr) = server.run(&[
        "cp",
        "--json",
        "--timeout",
        "30",
        source.to_str().unwrap(),
        &format!("{host}:"),
    ]);
    assert!(
        started.elapsed() < Duration::from_secs(12),
        "busy retries ran until the deadline: {:?}",
        started.elapsed()
    );
    assert_ne!(code, 0, "{stdout} {stderr}");
    assert!(stdout.is_empty(), "{stdout}");
    assert!(
        stderr.contains("upload server stayed busy after 8 tries:"),
        "{stderr}"
    );
    assert!(
        stderr.contains(phux_protocol::UPLOAD_CHUNK_RETRY_TEXT),
        "{stderr}"
    );
    assert!(!stderr.contains("\"code\":\"timeout\""), "{stderr}");
    assert_no_parts(&blocked);

    let tight = dir.path().join("quota-uploads");
    let server = ServerGuard::builder("cp-quota")
        .env("PHUX_UPLOAD_DIR", &tight)
        .env("PHUX_UPLOAD_MAX_BYTES", "1")
        .seed_command("/bin/sleep 600")
        .start();
    let host = whoami_host(&server);
    let started = Instant::now();
    let (code, stdout, stderr) = server.run(&[
        "cp",
        "--json",
        "--timeout",
        "30",
        source.to_str().unwrap(),
        &format!("{host}:"),
    ]);
    assert!(started.elapsed() < Duration::from_secs(2), "{stderr}");
    assert_ne!(code, 0, "{stdout} {stderr}");
    assert!(stdout.is_empty(), "{stdout}");
    assert!(stderr.contains("file upload quota exhausted"), "{stderr}");
    assert!(!stderr.contains("\"code\":\"timeout\""), "{stderr}");
    assert_no_parts(&tight);
}

#[test]
#[ignore = "spawns a real private server; runs in the e2e lane"]
fn cp_resumes_when_the_upload_acknowledgement_is_lost() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("uploads");
    let source = dir.path().join("lost.bin");
    std::fs::write(&source, b"lost-ack").unwrap();
    let server = ServerGuard::builder("cp-lost-ack")
        .env("PHUX_UPLOAD_DIR", &root)
        .seed_command("/bin/sleep 600")
        .start();
    let host = whoami_host(&server);
    let trace = dir.path().join("trace");
    let mut cmd = server.cmd(&[
        "cp",
        "--json",
        source.to_str().unwrap(),
        &format!("{host}:"),
    ]);
    cmd.env("PHUX_TEST_CP_LOSE_ACK", "1");
    cmd.env("PHUX_TEST_CP_TRACE", &trace);
    let out = common::Out::of(&mut cmd);
    assert!(out.success(), "stderr={}", out.stderr);
    let doc: Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(
        std::fs::read(doc["dst_path"].as_str().unwrap()).unwrap(),
        b"lost-ack"
    );
    let trace = std::fs::read_to_string(&trace).unwrap();
    assert!(
        trace.lines().any(|line| line == "resume 0"),
        "lost ack was not resent: {trace}"
    );
    assert_no_parts(&root);

    let big = vec![0x3c; phux_protocol::wire::frame::MAX_FILE_UPLOAD_CHUNK + 64];
    let wide = dir.path().join("wide.bin");
    std::fs::write(&wide, &big).unwrap();
    let trace = dir.path().join("wide-trace");
    let mut cmd = server.cmd(&["cp", "--json", wide.to_str().unwrap(), &format!("{host}:")]);
    cmd.env("PHUX_TEST_CP_LOSE_ACK", "1");
    cmd.env("PHUX_TEST_CP_TRACE", &trace);
    let out = common::Out::of(&mut cmd);
    assert!(out.success(), "stderr={}", out.stderr);
    let doc: Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(
        std::fs::read(doc["dst_path"].as_str().unwrap()).unwrap(),
        big
    );
    let trace = std::fs::read_to_string(&trace).unwrap();
    assert!(
        trace.lines().any(|line| line == "resume 0"),
        "a lost first chunk was not resent: {trace}"
    );
    assert_no_parts(&root);
}

#[test]
#[ignore = "spawns a real private server; runs in the e2e lane"]
fn cp_refuses_oversize_fifo_directory_and_a_host_with_no_terminal() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("uploads");
    let server = ServerGuard::builder("cp-refuse")
        .env("PHUX_UPLOAD_DIR", &root)
        .seed_command("/bin/sleep 600")
        .start();
    let host = whoami_host(&server);
    let dest = format!("{host}:");

    let huge = dir.path().join("huge.bin");
    std::fs::File::create(&huge)
        .unwrap()
        .set_len(phux_protocol::wire::frame::MAX_FILE_UPLOAD_SIZE + 1)
        .unwrap();
    let (code, stdout, stderr) = server.run(&["cp", huge.to_str().unwrap(), &dest]);
    assert_ne!(code, 0);
    assert!(stdout.is_empty());
    assert!(
        stderr.contains(&phux_protocol::wire::frame::MAX_FILE_UPLOAD_SIZE.to_string()),
        "{stderr}"
    );

    let fifo = dir.path().join("fifo");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    let folder = dir.path().join("folder");
    std::fs::create_dir(&folder).unwrap();
    for path in [&fifo, &folder] {
        let (code, stdout, stderr) = server.run(&["cp", path.to_str().unwrap(), &dest]);
        assert_ne!(code, 0, "{}", path.display());
        assert!(stdout.is_empty());
        assert!(
            stderr.contains("not a regular file"),
            "{}: {stderr}",
            path.display()
        );
    }
    if root.exists() {
        let names: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert!(names.is_empty(), "a refusal published a file: {names:?}");
    }

    let (code, stdout, stderr) = server.run(&["cp", "--json", "/etc/hosts", "nosuch:"]);
    assert_ne!(code, 0);
    assert!(stdout.is_empty(), "{stdout}");
    assert!(stderr.contains("unknown host nosuch"), "{stderr}");
    assert!(stderr.contains("no_such_target"), "{stderr}");

    server.success(&["kill", "work", "--yes"]);
    let (code, stdout, stderr) = server.run(&["cp", "/etc/hosts", &dest]);
    assert_ne!(code, 0);
    assert!(stdout.is_empty());
    assert!(
        stderr.contains(&format!(
            "no live terminal on {host}; open one or pass --pane"
        )),
        "{stderr}"
    );
}

#[test]
#[ignore = "spawns real private servers; runs in the e2e lane"]
fn cp_surfaces_unsupported_satellite_route_verbatim() {
    let dir = tempfile::tempdir().unwrap();
    let hub_root = dir.path().join("hub-uploads");
    let leaf_root = dir.path().join("leaf-uploads");
    let source = dir.path().join("source.bin");
    std::fs::write(&source, b"unread").unwrap();
    let leaf = ServerGuard::builder("cp-old-leaf")
        .env_clear()
        .env("PHUX_UPLOAD_DIR", &leaf_root)
        .env("PHUX_TEST_OMIT_FILE_DOWNLOAD", "1")
        .seed_command("/bin/sleep 600")
        .start();
    let fake_ssh = fake_ssh(dir.path(), &[("leaf", &leaf.socket)]);
    let config = dir.path().join("hub-config");
    std::fs::create_dir_all(config.join("phux")).unwrap();
    std::fs::write(
        config.join("phux/config.toml"),
        "[[satellites]]\nname = \"leaf\"\nendpoint = \"ssh://leaf\"\n",
    )
    .unwrap();
    let hub = ServerGuard::builder("cp-old-hub")
        .env_clear()
        .env("XDG_CONFIG_HOME", &config)
        .env("PHUX_SSH", &fake_ssh)
        .env("PHUX_UPLOAD_DIR", &hub_root)
        .seed_command("/bin/sleep 600")
        .start_with(|cmd| {
            cmd.arg("--hub");
        });
    wait_for_satellite(&hub, "leaf");
    let host = whoami_host(&hub);
    let (code, stdout, stderr) = hub.run(&[
        "cp",
        &format!("leaf:{}", source.display()),
        &format!("{host}:"),
    ]);
    assert_ne!(code, 0, "{stdout}");
    assert!(stdout.is_empty(), "{stdout}");
    assert!(stderr.contains("UNSUPPORTED_SATELLITE_ROUTE"), "{stderr}");
    assert!(stderr.contains("lacks FILE_DOWNLOAD"), "{stderr}");
    assert!(
        !hub_root.exists() || std::fs::read_dir(&hub_root).unwrap().next().is_none(),
        "a refused copy published a file"
    );
}

fn copy_json(server: &ServerGuard, args: &[&str]) -> Value {
    let mut full = vec!["cp"];
    full.extend_from_slice(args);
    serde_json::from_str(&server.success(&full)).unwrap()
}

fn whoami_host(server: &ServerGuard) -> String {
    let doc: Value = serde_json::from_str(&server.success(&["whoami", "--json"])).unwrap();
    doc["host"].as_str().expect("whoami host").to_owned()
}

fn assert_no_parts(root: &Path) {
    if !root.exists() {
        return;
    }
    let parts: Vec<_> = std::fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name.to_string_lossy().contains(".part"))
        .collect();
    assert!(parts.is_empty(), "a partial upload remains: {parts:?}");
}

fn sha256_hex(bytes: &[u8]) -> String {
    phux_client::copy::sha256_hex(&Sha256::digest(bytes).into())
}

fn linked(
    prefix: &str,
    dir: &Path,
    hub_root: &Path,
    box_root: &Path,
) -> (ServerGuard, ServerGuard) {
    let box_host = ServerGuard::builder(&format!("{prefix}-box"))
        .env_clear()
        .env("PHUX_UPLOAD_DIR", box_root)
        .seed_command("/bin/sleep 600")
        .start();
    let fake_ssh = fake_ssh(dir, &[("box", &box_host.socket)]);
    let config = dir.join("hub-config");
    std::fs::create_dir_all(config.join("phux")).unwrap();
    std::fs::write(
        config.join("phux/config.toml"),
        "[[satellites]]\nname = \"box\"\nendpoint = \"ssh://box\"\n",
    )
    .unwrap();
    let hub = ServerGuard::builder(&format!("{prefix}-hub"))
        .env_clear()
        .env("XDG_CONFIG_HOME", &config)
        .env("PHUX_SSH", &fake_ssh)
        .env("PHUX_UPLOAD_DIR", hub_root)
        .seed_command("/bin/sleep 600")
        .start_with(|cmd| {
            cmd.arg("--hub");
        });
    wait_for_satellite(&hub, "box");
    (hub, box_host)
}

fn wait_for_satellite(hub: &ServerGuard, name: &str) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let view = rt
            .block_on(phux_client::state::get_state(&hub.socket))
            .unwrap();
        if view
            .snapshot()
            .resources
            .iter()
            .any(|row| row.id.host().is_some_and(|host| host.as_str() == name))
        {
            return;
        }
        assert!(Instant::now() < deadline, "satellite {name} never linked");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A fake `ssh` that runs `phux stdio-bridge` on the socket named by the host
/// after `--`.
fn fake_ssh(dir: &Path, hosts: &[(&str, &Path)]) -> PathBuf {
    let mut body = String::from("#!/bin/sh\nprev=\nhost=\nfor arg in \"$@\"; do\n");
    body.push_str(
        "  if [ \"$prev\" = \"--\" ]; then host=$arg; fi\n  prev=$arg\ndone\ncase \"$host\" in\n",
    );
    for (name, socket) in hosts {
        let _ = writeln!(
            body,
            "  {name}) exec \"{}\" stdio-bridge --socket \"{}\" ;;",
            runner::phux_bin(),
            socket.display()
        );
    }
    body.push_str("  *) echo \"unexpected host $host\" >&2; exit 1 ;;\nesac\n");
    let path = dir.join("fake-ssh");
    std::fs::write(&path, body).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}
