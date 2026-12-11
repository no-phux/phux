//! Corrupt package records cannot block or mutate a read-only health query.
#![cfg(unix)]
use crate::support::{TestHome, write_fixture_plugin};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn bounded_inspect(home: &TestHome) -> serde_json::Value {
    let out = tempfile::NamedTempFile::new_in(&home.scratch).unwrap();
    let err = tempfile::NamedTempFile::new_in(&home.scratch).unwrap();
    let mut child = home
        .command(&["plugin", "inspect", "--json"])
        .stdin(Stdio::null())
        .stdout(out.reopen().unwrap())
        .stderr(err.reopen().unwrap())
        .spawn()
        .unwrap();
    let pid = child.id();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(
                status.success(),
                "{}",
                std::fs::read_to_string(err.path()).unwrap()
            );
            return serde_json::from_str(&std::fs::read_to_string(out.path()).unwrap()).unwrap();
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("owned inspection child {pid} blocked on a nonregular package record");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn fifo(path: &Path) {
    assert!(Command::new("mkfifo").arg(path).status().unwrap().success());
}

#[test]
fn fifo_fences_and_locks_are_unknown_not_hangs_or_install_proof() {
    let home = TestHome::new();
    let source = home.scratch.join("source");
    write_fixture_plugin(&source, "example.record-io", "0.1.0", "0.0.1", "");
    assert_eq!(
        home.run(&["plugin", "install", source.to_str().unwrap()]).0,
        0
    );
    for name in [".writer.lock", "plugins.lock"] {
        let path = home.plugins_dir().join(name);
        let saved = home.scratch.join(format!("saved-{name}"));
        std::fs::rename(&path, &saved).unwrap();
        fifo(&path);
        let observed = bounded_inspect(&home);
        std::fs::remove_file(&path).unwrap();
        std::fs::rename(saved, path).unwrap();
        assert_eq!(observed["package_observer"]["available"], false);
        assert!(
            observed["package_observer"]["reason"]
                .as_str()
                .unwrap()
                .contains("regular file")
        );
        assert!(observed["health"]["plugins"][0]["package"]["value"].is_null());
    }
}

#[test]
fn fifo_bundle_selector_does_not_rewrite_old_code_or_claim_installed() {
    let home = TestHome::new();
    let root = home.xdg_data.join("phux");
    let starter = root.join("distros/starter");
    std::fs::create_dir_all(&starter).unwrap();
    std::fs::write(starter.join(".phux-bundled"), "old").unwrap();
    let (code, _, err) = home.run(&["config", "distro", "use", "starter"]);
    assert_eq!(code, 0, "{err}");
    let snapshot = phux_config::distro::bundled_snapshot(&root)
        .unwrap()
        .unwrap();
    let before = std::fs::read(snapshot.join("plugins/continuum/phux-plugin.toml")).unwrap();
    let selector = root.join(phux_config::distro::BUNDLED_POINTER);
    let saved = home.scratch.join("saved-selector");
    std::fs::rename(&selector, &saved).unwrap();
    fifo(&selector);
    let observed = bounded_inspect(&home);
    std::fs::remove_file(&selector).unwrap();
    std::fs::rename(saved, &selector).unwrap();
    for row in observed["health"]["plugins"].as_array().unwrap() {
        assert_eq!(row["package"]["value"]["state"], "failed");
        assert!(
            row["package"]["reason"]
                .as_str()
                .unwrap()
                .contains("regular file")
        );
    }
    let original = std::fs::read_to_string(&selector).unwrap();
    for (identity, expected) in [
        ("other.package", "does not match"),
        ("builtin.phux-bundle", "digest mismatch"),
    ] {
        let relative = format!(
            "plugins/revisions/{}/{}",
            phux_plugin::paths::identity_component(identity),
            "0".repeat(64)
        );
        let forged = root.join(&relative);
        std::fs::create_dir_all(forged.join("distros")).unwrap();
        std::fs::write(
            forged.join(".phux-bundled"),
            "Immutable built-in phux bundle fake\n",
        )
        .unwrap();
        std::fs::write(&selector, &relative).unwrap();
        let observed = bounded_inspect(&home);
        assert_eq!(
            std::fs::read_to_string(&selector).unwrap(),
            relative,
            "query does not repair records"
        );
        for row in observed["health"]["plugins"].as_array().unwrap() {
            assert_eq!(row["package"]["value"]["state"], "failed");
            assert!(
                row["package"]["reason"]
                    .as_str()
                    .unwrap()
                    .contains(expected)
            );
        }
        std::fs::write(&selector, &original).unwrap();
    }
    assert_eq!(
        std::fs::read(snapshot.join("plugins/continuum/phux-plugin.toml")).unwrap(),
        before
    );
}
