//! Real doctor CLI and package-owner evidence, with a private server/profile.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration test assertions"
)]
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;

#[path = "common/runner.rs"]
mod runner;

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn command(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(runner::phux_bin());
    command.current_dir(root).args(args);
    command
}

fn doctor(root: &Path, socket: &Path) -> serde_json::Value {
    let output = command(
        root,
        &["doctor", "--json", "--socket", socket.to_str().unwrap()],
    )
    .output()
    .unwrap();
    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
            panic!(
                "doctor did not return JSON: {error}; {}",
                String::from_utf8_lossy(&output.stderr)
            )
        });
    report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["name"] == "plugins")
        .unwrap()
        .clone()
}

fn boot(root: &Path, socket: &Path) -> Server {
    let mut server = command(root, &["server", "--no-seed", "--exit-after-idle", "120"]);
    server
        .arg("--socket")
        .arg(socket)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Server(server.spawn().unwrap())
}

fn installed_fixture(root: &Path) -> PathBuf {
    let source = root.join("source");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(source.join("phux-plugin.toml"), "id = 'doctor.package'\nname = 'Doctor package'\nversion = '0.1.0'\nmin_phux_version = '0.0.1'\n[[startup]]\nid = 'web'\ncommand = ['/bin/sleep', '30']\n").unwrap();
    std::fs::write(source.join("payload"), "original package bytes").unwrap();
    let config = root.join("config/phux/config.toml");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(&config, "").unwrap();
    let Output {
        status,
        stdout,
        stderr,
    } = command(
        root,
        &[
            "plugin",
            "install",
            source.to_str().unwrap(),
            "--yes",
            "--json",
        ],
    )
    .output()
    .unwrap();
    assert!(
        status.success(),
        "install: {}\n{}",
        String::from_utf8_lossy(&stdout),
        String::from_utf8_lossy(&stderr)
    );
    config
}

fn exercise(root: &Path) {
    let config = installed_fixture(root);
    let socket = root.join("phux2.sock");
    let server = boot(root, &socket);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let check = doctor(root, &socket);
        let detail = check["detail"].as_str().unwrap();
        if detail.contains("reload Reconciled") {
            assert_eq!(check["status"], "pass", "{check}");
            assert!(detail.contains("1 installed"), "{check}");
            assert!(!detail.contains("package unknown"), "{check}");
            assert!(detail.contains("frontend unknown"));
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{check}");
        std::thread::sleep(Duration::from_millis(10));
    }
    let source = phux_plugin::catalog::CatalogSnapshot::load(&config, 0).unwrap();
    let payload = source.manifests[0].plugin_root.join("payload");
    std::fs::write(&payload, "modified package bytes").unwrap();
    let modified = doctor(root, &socket);
    assert_eq!(modified["status"], "fail", "{modified}");
    assert!(modified["detail"].as_str().unwrap().contains("package"));
    assert!(
        !modified["detail"]
            .as_str()
            .unwrap()
            .contains("package unknown")
    );
    std::fs::write(payload, "original package bytes").unwrap();
    unavailable_owner_cases(root, &socket);
    drop(server);
}

fn unavailable_owner_cases(root: &Path, socket: &Path) {
    let store = root.join("data/phux/plugins");
    let lock = store.join("plugins.lock");
    let original = std::fs::read(&lock).unwrap();
    std::fs::write(&lock, "format = 999\nplugin = []\n").unwrap();
    let future = doctor(root, socket);
    assert_eq!(future["status"], "warn", "{future}");
    let detail = future["detail"].as_str().unwrap();
    assert!(detail.contains("package unknown"), "{future}");
    assert!(detail.contains("999"), "{future}");
    std::fs::write(&lock, original).unwrap();
    let fence = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(store.join(".writer.lock"))
        .unwrap();
    fence.lock().unwrap();
    let busy = doctor(root, socket);
    assert_eq!(busy["status"], "warn", "{busy}");
    let detail = busy["detail"].as_str().unwrap();
    assert!(detail.contains("package unknown"), "{busy}");
    assert!(detail.contains("busy"), "{busy}");
    drop(fence);
}

#[test]
fn actual_doctor_uses_package_owner_in_private_profile() {
    if let Some(root) = std::env::var_os("ACTIVATION_DOCTOR_PROFILE_ROOT") {
        exercise(&PathBuf::from(root));
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let root = home.path().canonicalize().unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap());
    for (key, _) in
        std::env::vars_os().filter(|(key, _)| key.to_string_lossy().starts_with("PHUX_"))
    {
        child.env_remove(key);
    }
    let output = child
        .args([
            "--exact",
            "actual_doctor_uses_package_owner_in_private_profile",
            "--nocapture",
        ])
        .env("ACTIVATION_DOCTOR_PROFILE_ROOT", &root)
        .env("HOME", &root)
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_STATE_HOME", root.join("state"))
        .env("XDG_RUNTIME_DIR", root.join("runtime"))
        .env("PHUX_PROFILE", "default")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
}
