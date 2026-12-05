//! Real CLI package lifecycle, exact restore, legacy state and writer races.
use crate::support::{TestHome, commit_all, init_repo, write_fixture_plugin};

fn install(home: &TestHome, source: &str) {
    let (code, _, err) = home.run(&["plugin", "install", source, "--yes"]);
    assert_eq!(code, 0, "{err}");
}
fn restore(home: &TestHome, id: &str) {
    let (code, _, err) = home.run(&["plugin", "restore", id, "--json"]);
    assert_eq!(code, 0, "{err}");
}

#[test]
fn immutable_update_keeps_old_cwd_unknown_data_and_disabled_intent() {
    let home = TestHome::new();
    let source = home.scratch.join("external");
    let id = "example.immutable";
    write_fixture_plugin(&source, id, "0.1.0", "0.0.1", "");
    install(&home, source.to_str().unwrap());
    let old = home.installed_dir(id);
    std::fs::write(old.join("unknown.sqlite"), "operator data").unwrap();
    assert_eq!(home.run(&["plugin", "disable", id]).0, 0);
    write_fixture_plugin(&source, id, "0.2.0", "0.0.1", "");
    let (code, _, err) = home.run(&["plugin", "update", id]);
    assert_eq!(code, 0, "{err}");
    let new = home.installed_dir(id);
    assert_ne!(old, new);
    assert!(new.join("phux-plugin.toml").is_file());
    assert_eq!(
        std::fs::read_to_string(old.join("unknown.sqlite")).unwrap(),
        "operator data"
    );
    assert!(
        std::fs::read_to_string(old.join("phux-plugin.toml"))
            .unwrap()
            .contains("0.1.0")
    );
    let (_, output, _) = home.run(&["plugin", "list", "--json"]);
    let doc: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(doc["plugins"][0]["enabled"], false);
}

#[test]
fn local_restore_uses_snapshot_offline_and_refuses_changed_missing_source() {
    let home = TestHome::new();
    let source = home.scratch.join("external");
    let id = "example.restore";
    write_fixture_plugin(&source, id, "0.1.0", "0.0.1", "");
    install(&home, source.to_str().unwrap());
    let original = home.installed_dir(id);
    let saved_source = home.scratch.join("offline");
    std::fs::rename(&source, &saved_source).unwrap();
    std::fs::write(home.config_toml(), "# restore pointer\n").unwrap();
    restore(&home, id);
    assert!(
        std::fs::read_to_string(home.config_toml())
            .unwrap()
            .contains(original.to_str().unwrap())
    );
    // Move the retained snapshot away, not delete it. Rebuild only exact source.
    std::fs::rename(&original, home.scratch.join("retained")).unwrap();
    std::fs::rename(&saved_source, &source).unwrap();
    write_fixture_plugin(&source, id, "0.2.0", "0.0.1", "");
    let before = std::fs::read(home.lockfile()).unwrap();
    let (code, _, err) = home.run(&["plugin", "restore", id]);
    assert_ne!(code, 0);
    assert!(err.contains("source digest mismatch"), "{err}");
    assert_eq!(std::fs::read(home.lockfile()).unwrap(), before);
}

#[test]
fn git_restore_reconstructs_pinned_content_not_moving_branch() {
    let home = TestHome::new();
    let repo = home.scratch.join("repo");
    let id = "example.git-restore";
    write_fixture_plugin(&repo, id, "0.1.0", "0.0.1", "");
    let url = init_repo(&repo, "one");
    install(&home, &url);
    let original = home.installed_dir(id);
    std::fs::rename(&original, home.scratch.join("retained")).unwrap();
    write_fixture_plugin(&repo, id, "0.2.0", "0.0.1", "");
    commit_all(&repo, "two");
    restore(&home, id);
    assert_eq!(home.installed_dir(id), original);
    assert!(
        std::fs::read_to_string(original.join("phux-plugin.toml"))
            .unwrap()
            .contains("0.1.0")
    );
}

#[test]
fn nondeterministic_build_output_cannot_claim_exact_restore() {
    let home = TestHome::new();
    let source = home.scratch.join("external");
    let id = "example.nondeterministic";
    write_fixture_plugin(
        &source,
        id,
        "0.1.0",
        "0.0.1",
        "[[build]]\ncommand = [\"sh\", \"-c\", \"head -c 32 /dev/urandom > nonce\"]",
    );
    install(&home, source.to_str().unwrap());
    let original = home.installed_dir(id);
    std::fs::rename(&original, home.scratch.join("retained")).unwrap();
    let before = std::fs::read(home.lockfile()).unwrap();
    let (code, _, err) = home.run(&["plugin", "restore", id]);
    assert_ne!(code, 0);
    assert!(err.contains("content digest mismatch"), "{err}");
    assert_eq!(std::fs::read(home.lockfile()).unwrap(), before);
    assert!(!original.exists());
}

#[test]
fn v1_restore_adopts_legacy_snapshot_retains_unknown_and_upgrades_lock() {
    let home = TestHome::new();
    let id = "example.legacy";
    let old = home.plugins_dir().join(id);
    write_fixture_plugin(&old, id, "0.1.0", "0.0.1", "");
    std::fs::write(old.join("unknown"), "keep").unwrap();
    std::fs::write(
        home.lockfile(),
        format!(
            "version = 1\n[[plugin]]\nid = '{id}'\nsource = 'dir'\nref = '/unavailable/source'\n"
        ),
    )
    .unwrap();
    restore(&home, id);
    let lock = std::fs::read_to_string(home.lockfile()).unwrap();
    assert!(lock.contains("version = 2"));
    assert!(lock.contains("content_digest"));
    assert!(!lock.contains("source_digest"));
    assert_eq!(
        std::fs::read_to_string(old.join("unknown")).unwrap(),
        "keep"
    );
    assert_eq!(
        std::fs::read_to_string(home.installed_dir(id).join("unknown")).unwrap(),
        "keep"
    );
}

#[test]
fn future_locks_are_never_rewritten() {
    let home = TestHome::new();
    std::fs::create_dir_all(home.plugins_dir()).unwrap();
    let text = "version = 999\nfuture = 'keep'\n";
    std::fs::write(home.lockfile(), text).unwrap();
    for args in [["plugin", "update"], ["plugin", "restore"]] {
        let (code, _, err) = home.run(&args);
        assert_ne!(code, 0);
        assert!(err.contains("newer than this phux reads"), "{err}");
        assert_eq!(std::fs::read_to_string(home.lockfile()).unwrap(), text);
    }
}

#[test]
fn simultaneous_installs_do_not_lose_config_or_lock_entries() {
    let home = TestHome::new();
    let first = home.scratch.join("first");
    let second = home.scratch.join("second");
    write_fixture_plugin(&first, "example.first", "0.1.0", "0.0.1", "");
    write_fixture_plugin(&second, "example.second", "0.1.0", "0.0.1", "");
    std::thread::scope(|scope| {
        let one = scope.spawn(|| install(&home, first.to_str().unwrap()));
        let two = scope.spawn(|| install(&home, second.to_str().unwrap()));
        one.join().unwrap();
        two.join().unwrap();
    });
    assert!(home.installed_dir("example.first").is_dir());
    assert!(home.installed_dir("example.second").is_dir());
    let (_, output, _) = home.run(&["plugin", "list", "--json"]);
    let doc: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(doc["plugins"].as_array().unwrap().len(), 2);
}
