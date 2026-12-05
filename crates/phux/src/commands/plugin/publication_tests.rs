//! Every recoverable pointer-publication boundary and conflict refusal.
use super::*;

fn fixture() -> (tempfile::TempDir, PathBuf, Journal) {
    let tmp = tempfile::tempdir().unwrap();
    let plugins = tmp.path().join("plugins");
    std::fs::create_dir(&plugins).unwrap();
    let config = tmp.path().join("config.toml");
    std::fs::write(&config, "# before\n").unwrap();
    let mut old = PluginLockFile::default();
    old.version = 1;
    let journal = Journal {
        version: 1,
        config,
        config_before: "# before\n".to_owned(),
        config_after: "# after\n".to_owned(),
        lock_before: old,
        lock_after: PluginLockFile::default(),
    };
    (tmp, plugins, journal)
}
fn seed(plugins: &Path, journal: &Journal) {
    atomic_write(
        &plugins.join(JOURNAL),
        &serde_json::to_string(journal).unwrap(),
    )
    .unwrap();
}

#[test]
fn recovers_before_config_after_config_and_after_lock_cuts() {
    for cut in 0..3 {
        let (_tmp, plugins, journal) = fixture();
        // An actual legacy lock exists at the first boundary.
        std::fs::write(plugins.join("plugins.lock"), "version = 1\n").unwrap();
        seed(&plugins, &journal);
        if cut >= 1 {
            std::fs::write(&journal.config, &journal.config_after).unwrap();
        }
        if cut >= 2 {
            write_lockfile(&plugins, &journal.lock_after).unwrap();
        }
        recover(&plugins).unwrap();
        assert_eq!(
            std::fs::read_to_string(&journal.config).unwrap(),
            journal.config_after
        );
        assert_eq!(read_lockfile(&plugins).unwrap(), journal.lock_after);
        assert!(!plugins.join(JOURNAL).exists());
        recover(&plugins).unwrap();
    }
}

#[test]
fn externally_edited_config_is_preserved_and_journal_kept() {
    let (_tmp, plugins, journal) = fixture();
    seed(&plugins, &journal);
    std::fs::write(&journal.config, "# operator changed\n").unwrap();
    let err = recover(&plugins).unwrap_err();
    assert!(err.contains("config changed"), "{err}");
    assert_eq!(
        std::fs::read_to_string(&journal.config).unwrap(),
        "# operator changed\n"
    );
    assert!(plugins.join(JOURNAL).exists());
}

#[test]
fn future_lock_refuses_recovery_without_any_rewrite() {
    let (_tmp, plugins, journal) = fixture();
    seed(&plugins, &journal);
    std::fs::write(
        plugins.join("plugins.lock"),
        "version = 999\nfuture = true\n",
    )
    .unwrap();
    assert!(recover(&plugins).unwrap_err().contains("newer than"));
    assert_eq!(
        std::fs::read_to_string(&journal.config).unwrap(),
        journal.config_before
    );
    assert_eq!(
        std::fs::read_to_string(plugins.join("plugins.lock")).unwrap(),
        "version = 999\nfuture = true\n"
    );
    assert!(plugins.join(JOURNAL).exists());
}

#[test]
fn changed_lock_refuses_recovery_without_overwriting_config() {
    let (_tmp, plugins, journal) = fixture();
    seed(&plugins, &journal);
    let operator = "version = 1\n[[plugin]]\nid = 'operator.plugin'\nsource = 'dir'\nref = '/operator/source'\n";
    std::fs::write(plugins.join("plugins.lock"), operator).unwrap();
    assert!(recover(&plugins).unwrap_err().contains("lock changed"));
    assert_eq!(
        std::fs::read_to_string(plugins.join("plugins.lock")).unwrap(),
        operator
    );
    assert_eq!(
        std::fs::read_to_string(&journal.config).unwrap(),
        journal.config_before
    );
    assert!(plugins.join(JOURNAL).exists());
}

#[test]
fn missing_promoted_revision_never_publishes_a_config_pointer() {
    let (_tmp, plugins, mut journal) = fixture();
    let digest = "a".repeat(64);
    let identity = phux_plugin::paths::identity_component("example.missing");
    journal.lock_after = toml::from_str(&format!("version = 2\n[[plugin]]\nid = 'example.missing'\nsource = 'dir'\nref = '/source'\ncontent_digest = '{digest}'\ndirectory = 'revisions/{identity}/{digest}'\n")).unwrap();
    seed(&plugins, &journal);
    assert!(recover(&plugins).is_err());
    assert_eq!(
        std::fs::read_to_string(&journal.config).unwrap(),
        journal.config_before
    );
    assert!(plugins.join(JOURNAL).exists());
}

#[test]
fn failed_atomic_replace_preserves_the_existing_target() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("plugins.lock");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("operator-data"), "keep").unwrap();
    assert!(atomic_write(&path, "not published").is_err());
    assert_eq!(
        std::fs::read_to_string(path.join("operator-data")).unwrap(),
        "keep"
    );
    assert_eq!(
        std::fs::read_dir(tmp.path()).unwrap().count(),
        1,
        "failed temp file is cleaned up"
    );
}
