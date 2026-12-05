//! Actual CLI consumers of common owner-sourced extension health.
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use crate::support::{TestHome, write_fixture_plugin};

fn install(home: &TestHome, id: &str) -> PathBuf {
    let source = home.scratch.join(id);
    write_fixture_plugin(&source, id, "0.1.0", "0.0.1", "");
    let (code, _, error) = home.run(&["plugin", "install", source.to_str().unwrap()]);
    assert_eq!(code, 0, "{error}");
    home.installed_dir(id)
}
fn query(home: &TestHome, args: &[&str]) -> serde_json::Value {
    let (code, output, error) = home.run(args);
    assert_eq!(code, 0, "{error}");
    serde_json::from_str(&output).unwrap()
}
fn inspected(home: &TestHome, id: &str) -> serde_json::Value {
    query(home, &["plugin", "inspect", id, "--json"])
}

#[test]
fn installed_and_linked_are_verified_independent_of_native_or_server_activity() {
    let home = TestHome::new();
    let installed = install(&home, "example.installed-health");
    let linked = home.scratch.join("external-link");
    write_fixture_plugin(&linked, "example.linked-health", "0.2.0", "0.0.1", "");
    assert_eq!(home.run(&["plugin", "link", linked.to_str().unwrap()]).0, 0);
    let value = query(&home, &["plugin", "list", "--json"]);
    let rows = value["health"]["plugins"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["package"]["value"]["state"], "installed");
    assert_eq!(
        Path::new(rows[0]["package"]["value"]["root"].as_str().unwrap()),
        installed.canonicalize().unwrap()
    );
    assert_eq!(rows[0]["package_version"]["value"], "0.1.0");
    assert_eq!(rows[1]["package"]["value"]["state"], "linked");
    assert_eq!(rows[1]["package_version"]["value"], "0.2.0");
    assert!(value["health"]["frontend"]["value"].is_null());
    assert!(value["health"]["server"]["value"].is_null());
    for row in rows {
        assert!(row["contributions"][0]["activation"]["value"].is_null());
    }
    assert_eq!(
        value["plugins"][0]["actions"][0]["id"], "open",
        "legacy JSON readers retain declaration fields"
    );
    assert_eq!(
        home.run(&["plugin", "disable", "example.installed-health"])
            .0,
        0
    );
    let value = inspected(&home, "example.installed-health");
    let row = &value["health"]["plugins"][0];
    assert_eq!(row["enabled"], false);
    assert_eq!(row["package"]["value"]["state"], "installed");
    assert_eq!(row["package_version"]["value"], "0.1.0");
    assert!(row["frontend_version"]["value"].is_null());
}

#[test]
fn missing_invalid_disabled_and_duplicate_rows_remain_visible() {
    let home = TestHome::new();
    let valid = home.scratch.join("valid");
    let invalid = home.scratch.join("invalid.toml");
    let missing = home.scratch.join("missing.toml");
    write_fixture_plugin(&valid, "example.disabled", "0.1.0", "0.0.1", "");
    std::fs::write(&invalid, "not valid TOML [").unwrap();
    std::fs::create_dir_all(home.config_toml().parent().unwrap()).unwrap();
    std::fs::write(home.config_toml(), format!("[[plugins]]\nmanifest = '{}'\nenabled = false\n[[plugins]]\nmanifest = '{}'\n[[plugins]]\nmanifest = '{}'\n", valid.display(), invalid.display(), missing.display())).unwrap();
    let value = query(&home, &["plugin", "list", "--json"]);
    let rows = value["health"]["plugins"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["enabled"], false);
    assert_eq!(rows[1]["catalog_status"], "invalid");
    assert_eq!(rows[1]["package"]["value"]["state"], "failed");
    assert_eq!(rows[2]["package"]["value"]["state"], "missing");
    assert!(!rows[2]["diagnostics"].as_array().unwrap().is_empty());
    let one = inspected(&home, missing.to_str().unwrap());
    assert_eq!(one["health"]["plugins"].as_array().unwrap().len(), 1);
    let (code, _, err) = home.run(&["plugin", "inspect", "no-match", "--json"]);
    assert_ne!(code, 0);
    assert!(serde_json::from_str::<serde_json::Value>(&err).unwrap()["error"].is_object());

    std::fs::write(
        home.config_toml(),
        format!(
            "[[plugins]]\nmanifest = '{}'\n[[plugins]]\nmanifest = '{}'\n",
            valid.display(),
            valid.display()
        ),
    )
    .unwrap();
    let value = query(&home, &["plugin", "list", "--json"]);
    for row in value["health"]["plugins"].as_array().unwrap() {
        assert_eq!(row["catalog_status"], "conflict");
        assert!(
            row["package"]["value"].is_null(),
            "duplicate path facts never become first-wins installed/linked"
        );
    }
}

#[test]
fn tampered_missing_or_mismatched_installs_never_become_linked_or_healthy() {
    let home = TestHome::new();
    let id = "example.tamper-health";
    let installed = install(&home, id);
    std::fs::write(installed.join("payload.txt"), "tampered").unwrap();
    let value = inspected(&home, id);
    assert_eq!(
        value["health"]["plugins"][0]["package"]["value"]["state"],
        "failed"
    );
    assert!(
        value["health"]["plugins"][0]["package"]["reason"]
            .as_str()
            .unwrap()
            .contains("digest mismatch")
    );
    assert!(value["health"]["plugins"][0]["package_version"]["value"].is_null());
    std::fs::write(installed.join("payload.txt"), "payload").unwrap();
    let mut lock: toml_edit::DocumentMut = std::fs::read_to_string(home.lockfile())
        .unwrap()
        .parse()
        .unwrap();
    lock["plugin"][0]["id"] = toml_edit::value("other.identity");
    let before = lock.to_string();
    std::fs::write(home.lockfile(), &before).unwrap();
    let value = inspected(&home, id);
    assert_eq!(value["package_observer"]["available"], false);
    assert!(value["health"]["plugins"][0]["package"]["value"].is_null());
    assert_eq!(std::fs::read_to_string(home.lockfile()).unwrap(), before);
    std::fs::rename(
        installed.join("phux-plugin.toml"),
        installed.join("saved.toml"),
    )
    .unwrap();
    let value = query(&home, &["plugin", "list", "--json"]);
    assert_eq!(value["health"]["plugins"].as_array().unwrap().len(), 1);
    assert_eq!(value["health"]["plugins"][0]["catalog_status"], "invalid");
}

#[test]
fn future_duplicate_pending_and_busy_records_are_unknown_and_never_recovered_by_queries() {
    let home = TestHome::new();
    let id = "example.unavailable-health";
    install(&home, id);
    let original = std::fs::read_to_string(home.lockfile()).unwrap();
    for text in [
        "version = 999\nfuture = true\n".to_owned(),
        format!(
            "version = 1\n[[plugin]]\nid = '{id}'\nsource = 'dir'\nref = '/one'\n[[plugin]]\nid = '{id}'\nsource = 'dir'\nref = '/two'\n"
        ),
    ] {
        std::fs::write(home.lockfile(), &text).unwrap();
        let value = inspected(&home, id);
        assert_eq!(value["package_observer"]["available"], false);
        assert!(value["health"]["plugins"][0]["package"]["value"].is_null());
        assert_eq!(std::fs::read_to_string(home.lockfile()).unwrap(), text);
    }
    std::fs::write(home.lockfile(), &original).unwrap();
    let journal = home.plugins_dir().join(".publication.json");
    std::fs::write(&journal, "unfinished publication").unwrap();
    let value = inspected(&home, id);
    assert_eq!(value["package_observer"]["available"], false);
    assert!(
        value["package_observer"]["reason"]
            .as_str()
            .unwrap()
            .contains("pending recovery")
    );
    assert_eq!(
        std::fs::read_to_string(&journal).unwrap(),
        "unfinished publication"
    );
    std::fs::remove_file(journal).unwrap();
    let fence = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(home.plugins_dir().join(".writer.lock"))
        .unwrap();
    fence.lock().unwrap();
    let started = Instant::now();
    let value = inspected(&home, id);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(value["package_observer"]["available"], false);
    drop(fence);
    assert_eq!(
        inspected(&home, id)["health"]["plugins"][0]["package"]["value"]["state"],
        "installed"
    );
}

#[test]
fn read_only_queries_do_not_create_a_store_and_managed_looking_paths_are_not_provenance() {
    let home = TestHome::new();
    let linked = home.scratch.join("linked");
    write_fixture_plugin(&linked, "example.read-only", "0.1.0", "0.0.1", "");
    std::fs::create_dir_all(home.config_toml().parent().unwrap()).unwrap();
    std::fs::write(
        home.config_toml(),
        format!("[[plugins]]\nmanifest = '{}'\n", linked.display()),
    )
    .unwrap();
    let value = inspected(&home, "example.read-only");
    assert_eq!(
        value["health"]["plugins"][0]["package"]["value"]["state"],
        "linked"
    );
    assert!(
        !home.plugins_dir().exists(),
        "read-only observation cannot bootstrap or rewrite the package manager"
    );
    let forged = home
        .plugins_dir()
        .join("revisions")
        .join(phux_plugin::paths::identity_component("example.forged"))
        .join("a".repeat(64));
    write_fixture_plugin(&forged, "example.forged", "0.1.0", "0.0.1", "");
    std::fs::write(
        home.config_toml(),
        format!("[[plugins]]\nmanifest = '{}'\n", forged.display()),
    )
    .unwrap();
    let value = inspected(&home, "example.forged");
    assert_eq!(
        value["health"]["plugins"][0]["package"]["value"]["state"],
        "failed"
    );
    assert!(
        value["health"]["plugins"][0]["package"]["reason"]
            .as_str()
            .unwrap()
            .contains("does not match")
    );
}

#[test]
fn legacy_lock_is_unknown_until_exact_snapshot_adoption() {
    let home = TestHome::new();
    let id = "example.v1-health";
    let old = home.plugins_dir().join(id);
    write_fixture_plugin(&old, id, "0.1.0", "0.0.1", "");
    std::fs::create_dir_all(home.config_toml().parent().unwrap()).unwrap();
    std::fs::write(
        home.config_toml(),
        format!("[[plugins]]\nmanifest = '{}'\n", old.display()),
    )
    .unwrap();
    let text = format!("version = 1\n[[plugin]]\nid = '{id}'\nsource = 'dir'\nref = '/offline'\n");
    std::fs::write(home.lockfile(), &text).unwrap();
    let value = inspected(&home, id);
    assert!(value["health"]["plugins"][0]["package"]["value"].is_null());
    assert!(
        value["package_observer"]["diagnostics"][0]
            .as_str()
            .unwrap()
            .contains("legacy v1")
    );
    assert_eq!(std::fs::read_to_string(home.lockfile()).unwrap(), text);
    assert_eq!(home.run(&["plugin", "restore", id]).0, 0);
    assert_eq!(
        inspected(&home, id)["health"]["plugins"][0]["package"]["value"]["state"],
        "installed"
    );
}

#[cfg(unix)]
struct PrivateServer {
    child: Child,
    pid: u32,
    socket: PathBuf,
    tmp: tempfile::TempDir,
}
#[cfg(unix)]
impl PrivateServer {
    fn start(home: &TestHome) -> Self {
        let tmp = tempfile::Builder::new()
            .prefix("phux-pkg-health-")
            .tempdir_in("/tmp")
            .unwrap();
        let socket = tmp.path().join("phux/phux.sock");
        std::fs::create_dir(socket.parent().unwrap()).unwrap();
        let log = std::fs::File::create(tmp.path().join("server.log")).unwrap();
        let child = home
            .command(&[
                "server",
                "--no-seed",
                "--exit-after-idle",
                "120",
                "--socket",
                socket.to_str().unwrap(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .unwrap();
        let pid = child.id();
        Self {
            child,
            pid,
            socket,
            tmp,
        }
    }
    fn inspect(&self, home: &TestHome) -> serde_json::Value {
        let (code, output, err) = home.run_with(&["plugin", "inspect", "--json"], |cmd| {
            cmd.env("PHUX_SOCKET", &self.socket);
        });
        assert_eq!(code, 0, "{err}");
        serde_json::from_str(&output).unwrap()
    }
}
#[cfg(unix)]
impl Drop for PrivateServer {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_some() {
            return;
        }
        let _ = nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(i32::try_from(self.pid).unwrap()),
            nix::sys::signal::Signal::SIGTERM,
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(unix)]
#[test]
fn real_private_hello_observes_runtime_retries_not_another_clients_native_activity() {
    let home = TestHome::new();
    let source = home.scratch.join("observed");
    write_fixture_plugin(&source, "example.observed-health", "0.1.0", "0.0.1", "");
    let manifest = source.join("phux-plugin.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, format!("{text}\n[[startup]]\nid = 'stopped'\ncommand = ['/bin/sh', '-c', 'exit 0']\n[[startup]]\nid = 'retry'\ncommand = ['/bin/sh', '-c', 'exit 7']\n")).unwrap();
    assert_eq!(
        home.run(&["plugin", "install", source.to_str().unwrap()]).0,
        0
    );
    let server = PrivateServer::start(&home);
    let deadline = Instant::now() + Duration::from_secs(15);
    let observed = loop {
        let value = server.inspect(&home);
        let runtime = value["health"]["plugins"][0]["runtime"].as_array().unwrap();
        let retry = runtime
            .iter()
            .any(|row| row["entry_id"] == "retry" && row["activation"]["value"] == "backoff");
        if retry && value["health"]["server"]["value"]["reload"] == "reconciled" {
            break value;
        }
        assert!(
            Instant::now() < deadline,
            "server {} never reported actual activation: {value}",
            server.pid
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    let (code, output, error) = home.run_with(&["plugin", "inspect", "--json"], |cmd| {
        cmd.env("XDG_RUNTIME_DIR", server.tmp.path())
            .env("PHUX_WS_ADDR", "ws://127.0.0.1:9");
    });
    assert_eq!(code, 0, "{error}");
    let remote: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert!(
        remote["health"]["server"]["value"].is_null(),
        "remote selection must not borrow the reachable default local server"
    );
    assert!(observed["health"]["frontend"]["value"].is_null());
    assert!(observed["health"]["plugins"][0]["contributions"][0]["activation"]["value"].is_null());
    let runtime = observed["health"]["plugins"][0]["runtime"]
        .as_array()
        .unwrap();
    assert!(
        runtime
            .iter()
            .any(|row| row["entry_id"] == "stopped" && row["activation"]["value"] == "stopped")
    );
    let retry = runtime
        .iter()
        .find(|row| row["entry_id"] == "retry")
        .unwrap();
    assert!(retry["observed"]["retry_after_ms"].as_u64().is_some());
    let (code, text, err) = home.run_with(&["plugin", "inspect"], |cmd| {
        cmd.env("PHUX_SOCKET", &server.socket);
    });
    assert_eq!(code, 0, "{err}");
    assert!(
        text.contains("requested=")
            && text.contains("reconciled=")
            && text.contains("retry_after_ms="),
        "{text}"
    );
    let report = home.scratch.join("state/phux/plugin-activation.json");
    let cached = std::fs::read(&report).unwrap();
    let socket = server.socket.clone();
    drop(server);
    std::fs::write(report, cached).unwrap();
    let (code, output, err) = home.run_with(&["plugin", "inspect", "--json"], |cmd| {
        cmd.env("PHUX_SOCKET", &socket);
    });
    assert_eq!(code, 0, "{err}");
    let value: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert!(
        value["health"]["server"]["value"].is_null(),
        "cached report cannot supply live activity"
    );
}
