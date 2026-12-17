use super::*;
use phux_protocol::share::{ShareAnswer, ShareChangeOp, ShareRequest};
use sha2::Digest;

use crate::share::test_fix::{ls, write};

fn notes() -> (tempfile::TempDir, PathBuf) {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().canonicalize().unwrap().join("notes");
    std::fs::create_dir_all(&root).unwrap();
    (scratch, root)
}

fn open_notes(root: &Path) -> ShareStore {
    ShareStore::open(root, &root.with_extension("db")).unwrap()
}

#[test]
fn an_external_edit_is_journaled_and_reserved_names_are_not() {
    let _guard = scan_lock();
    let (_scratch, root) = notes();
    let mut store = open_notes(&root);
    publish(&mut store, "note", b"old");
    std::fs::write(root.join("note"), b"newer").unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(root.join(".git").join("config"), b"secret").unwrap();
    std::fs::create_dir_all(root.join(".phux-share")).unwrap();
    std::fs::write(root.join(".phux-share").join("secret"), b"secret").unwrap();
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::write(root.join("sub/.PHUX-SHARE"), b"secret").unwrap();
    std::os::unix::fs::symlink("/etc/passwd", root.join("link")).unwrap();
    store.scan().unwrap();
    let changes = rows(&mut store);
    let external: Vec<_> = changes
        .iter()
        .filter(|change| change.op == ShareChangeOp::External)
        .map(|change| change.path.as_str())
        .collect();
    assert_eq!(external, vec!["note"]);
    assert!(changes.iter().all(|change| {
        SharePath::parse(&change.path).is_ok()
            && !change.path.contains("passwd")
            && !change.path.to_ascii_lowercase().contains(".phux-share")
            && !change.path.to_ascii_lowercase().contains(".git")
    }));
}

#[test]
fn a_file_created_outside_after_the_first_pass_is_external() {
    let _guard = scan_lock();
    let (_scratch, root) = notes();
    let mut store = open_notes(&root);
    std::fs::write(root.join("already"), b"there").unwrap();
    store.scan().unwrap();
    let changes = rows(&mut store);
    assert!(
        changes.is_empty(),
        "the first pass only records what was already there"
    );
    std::fs::write(root.join("later"), b"appeared").unwrap();
    store.scan().unwrap();
    let changes = rows(&mut store);
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(changes[0].op, ShareChangeOp::External);
    assert_eq!(changes[0].path, "later");
    assert!(changes[0].actor_credential.is_empty());
}

#[test]
fn a_same_second_edit_is_seen_by_its_nanoseconds() {
    let _guard = scan_lock();
    let (_scratch, root) = notes();
    let mut store = open_notes(&root);
    publish(&mut store, "note", b"aaaa");
    let path = root.join("note");
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    let since = modified
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let nanos = since.subsec_nanos();
    let adjusted = if nanos == 0 { 1 } else { nanos - 1 };
    let tweaked = std::time::UNIX_EPOCH + Duration::new(since.as_secs(), adjusted);
    std::fs::write(&path, b"bbbb").unwrap();
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_times(std::fs::FileTimes::new().set_modified(tweaked))
        .unwrap();
    drop(file);
    store.scan().unwrap();
    let external = external_rows(&mut store);
    assert_eq!(external.len(), 1, "{external:?}");
    assert_eq!(external[0].path, "note");
}

#[test]
fn one_pass_wakes_once_for_the_batch() {
    let _guard = scan_lock();
    let (_scratch, root) = notes();
    let mut store = open_notes(&root);
    store.scan().unwrap();
    std::fs::write(root.join("one"), b"a").unwrap();
    std::fs::write(root.join("two"), b"b").unwrap();
    let before = journal::pokes_for(store.key());
    store.scan().unwrap();
    let woke = journal::pokes_for(store.key()) - before;
    let external = external_rows(&mut store);
    assert_eq!(external.len(), 2, "{external:?}");
    assert_eq!(woke, 1, "one pass wakes once, not once per file");
}

fn scan_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn publish(store: &mut ShareStore, path: &str, data: &[u8]) {
    let wrote = store.perform(write(path, data));
    assert!(matches!(wrote, ShareAnswer::Write { staged: false, .. }));
}

fn rows(store: &mut ShareStore) -> Vec<phux_protocol::share::ShareChange> {
    let ShareAnswer::Changes { changes, .. } = store.poll_changes(0, 100).unwrap() else {
        panic!("cursor");
    };
    changes
}

fn external_rows(store: &mut ShareStore) -> Vec<phux_protocol::share::ShareChange> {
    rows(store)
        .into_iter()
        .filter(|change| change.op == ShareChangeOp::External)
        .collect()
}

#[test]
fn a_publish_during_hashing_is_not_forbidden() {
    let _guard = scan_lock();
    let (_scratch, root) = notes();
    let mut store = open_notes(&root);
    publish(&mut store, "note", b"old");
    std::fs::write(root.join("note"), b"newer").unwrap();
    *DURING_HASH
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new(move || {
        let started = std::time::Instant::now();
        let mut other = open_notes(&root);
        let wrote = other.perform(write("side", b"ok"));
        assert!(
            started.elapsed() < Duration::from_millis(1000),
            "the publish waited on the scan's transaction"
        );
        assert!(
            matches!(wrote, ShareAnswer::Write { staged: false, .. }),
            "{wrote:?}"
        );
    }));
    store.scan().unwrap();
}

#[test]
fn a_removal_between_snapshot_and_walk_is_not_journaled_twice() {
    let _guard = scan_lock();
    let (_scratch, root) = notes();
    let mut store = open_notes(&root);
    publish(&mut store, "note", b"one");
    *AFTER_SNAPSHOT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new(move || {
        let mut other = open_notes(&root);
        let removed = other.perform(ShareRequest::Rm {
            path: "note".to_owned(),
            base_rev: None,
        });
        assert!(
            matches!(removed, ShareAnswer::Removed { .. }),
            "{removed:?}"
        );
    }));
    store.scan().unwrap();
    let note: Vec<_> = rows(&mut store)
        .into_iter()
        .filter(|change| change.path == "note")
        .collect();
    assert!(
        note.iter()
            .all(|change| change.op != ShareChangeOp::External),
        "{note:?}"
    );
    assert_eq!(note.len(), 2, "{note:?}");
    assert_eq!(note[0].op, ShareChangeOp::Create);
    assert_eq!(note[1].op, ShareChangeOp::Rm);
}

#[test]
fn a_nested_file_is_stat_on_the_open_directory() {
    let _guard = scan_lock();
    let (_scratch, root) = notes();
    std::fs::create_dir_all(root.join("sub")).unwrap();
    let mut store = open_notes(&root);
    publish(&mut store, "sub/note", b"one");
    DESCENTS.store(0, std::sync::atomic::Ordering::Relaxed);
    store.scan().unwrap();
    assert_eq!(
        DESCENTS.load(std::sync::atomic::Ordering::Relaxed),
        1,
        "statting a file must use the directory the walk already opened"
    );
}

#[test]
fn the_scanner_does_not_tick_without_a_share() {
    let state = crate::state::SharedState::new();
    assert!(!should_tick(&state));
}

#[test]
fn a_publish_during_the_scan_is_not_journaled_again() {
    let _guard = scan_lock();
    let (_scratch, root) = notes();
    let mut store = open_notes(&root);
    publish(&mut store, "note", b"one");
    *AFTER_SNAPSHOT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new(move || {
        let mut other = open_notes(&root);
        publish(&mut other, "note", b"two");
    }));
    store.scan().unwrap();
    let note: Vec<_> = rows(&mut store)
        .into_iter()
        .filter(|change| change.path == "note")
        .collect();
    assert!(
        note.iter()
            .all(|change| change.op != ShareChangeOp::External),
        "{note:?}"
    );
    assert_eq!(note.len(), 2, "{note:?}");
    assert_eq!(note[1].rev, 2);
}

#[test]
fn a_file_published_after_the_snapshot_is_not_created_twice() {
    let _guard = scan_lock();
    let (_scratch, root) = notes();
    let mut store = open_notes(&root);
    store.scan().unwrap();
    *AFTER_SNAPSHOT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new(move || {
        let mut other = open_notes(&root);
        publish(&mut other, "born", b"new");
    }));
    store.scan().unwrap();
    let changes = rows(&mut store);
    assert!(
        changes
            .iter()
            .all(|change| change.op != ShareChangeOp::External),
        "{changes:?}"
    );
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(changes[0].op, ShareChangeOp::Create);
    assert_eq!(changes[0].path, "born");
    assert_eq!(changes[0].rev, 1);
}

#[test]
fn a_file_recreated_before_the_removal_is_kept() {
    let _guard = scan_lock();
    let (_scratch, root) = notes();
    let mut store = open_notes(&root);
    publish(&mut store, "note", b"one");
    std::fs::remove_file(root.join("note")).unwrap();
    *BEFORE_REMOVE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new(move || {
        std::fs::write(root.join("note"), b"back").unwrap();
    }));
    store.scan().unwrap();
    let changes = rows(&mut store);
    assert!(
        changes
            .iter()
            .all(|change| change.op != ShareChangeOp::External),
        "{changes:?}"
    );
}

#[test]
fn a_deleted_file_is_journaled_once() {
    let _guard = scan_lock();
    let (_scratch, root) = notes();
    let mut store = open_notes(&root);
    publish(&mut store, "note", b"one");
    std::fs::remove_file(root.join("note")).unwrap();
    store.scan().unwrap();
    let external = external_rows(&mut store);
    assert_eq!(external.len(), 1, "{external:?}");
    assert_eq!(external[0].path, "note");
    assert_eq!(external[0].size, 0);
}

#[test]
fn an_incomplete_pass_is_not_baselined_and_keeps_the_file() {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            FORCE_INCOMPLETE.store(false, std::sync::atomic::Ordering::Relaxed);
        }
    }
    let _guard = scan_lock();
    let _reset = Reset;
    FORCE_INCOMPLETE.store(true, std::sync::atomic::Ordering::Relaxed);
    let (_scratch, root) = notes();
    let mut store = open_notes(&root);
    std::fs::write(root.join("keep"), b"x").unwrap();
    store.scan().unwrap();
    let ShareAnswer::Ls { baselined, .. } = store.perform(ls("")) else {
        panic!("ls");
    };
    assert!(!baselined, "a pass that stops short is not baselined");
    std::fs::remove_file(root.join("keep")).unwrap();
    store.scan().unwrap();
    FORCE_INCOMPLETE.store(false, std::sync::atomic::Ordering::Relaxed);
    store.scan().unwrap();
    let external = external_rows(&mut store);
    assert_eq!(external.len(), 1, "{external:?}");
    assert_eq!(external[0].path, "keep");
}

#[test]
fn an_excluded_file_is_not_in_the_scan() {
    let _guard = scan_lock();
    let (_scratch, root) = notes();
    let mut store = open_notes(&root);
    store.scan().unwrap();
    std::fs::write(root.join(".env"), b"secret").unwrap();
    std::fs::write(root.join("keep"), b"visible").unwrap();
    store.scan().unwrap();
    let secret = hex::encode(sha2::Sha256::digest(b"secret"));
    let changes = rows(&mut store);
    assert!(
        changes.iter().any(|change| change.path == "keep"),
        "{changes:?}"
    );
    assert!(
        changes
            .iter()
            .all(|change| change.path != ".env" && change.sha256 != secret),
        "{changes:?}"
    );
    assert!(
        super::super::db::identity(&store.db, ".env")
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_scan_tick_reads_the_live_excludes() {
    let scratch = crate::test_support::share_test_scratch();
    let dir = scratch.path().to_path_buf();
    let state = crate::state::SharedState::new();
    let door = state.with(|server| server.federation().adopter().share().clone());
    let cfg = phux_config::ShareCfg {
        enabled: true,
        entries: vec![phux_config::ShareEntry {
            name: "notes".to_owned(),
            path: dir.display().to_string(),
            joined: phux_config::JoinedAccess::Rw,
            exclude: Vec::new(),
        }],
        excludes: vec!["secret".to_owned()],
        ..phux_config::ShareCfg::default()
    };
    door.set_config_reader(move || Ok((cfg.clone(), Vec::new())));
    let found = jobs(&state);
    assert!(
        found
            .iter()
            .any(|job| job.excludes.iter().any(|name| name == "secret")),
        "scan missed the live exclude"
    );
}

#[test]
fn a_scan_tick_does_not_journal_a_file_excluded_after_start() -> std::io::Result<()> {
    crate::test_support::with_private_state(
        a_scan_tick_does_not_journal_a_file_excluded_after_start,
        check_live_exclude,
    )
}

fn check_live_exclude() {
    let _guard = scan_lock();
    let scratch = crate::test_support::share_test_scratch();
    let dir = scratch.path().to_path_buf();
    let root = dir.join("notes");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("secret"), b"one").unwrap();
    let config = dir.join("config.toml");
    let open = format!(
        "[share]\nenabled = true\n\n[[share.entries]]\nname = \"notes\"\npath = \"{}\"\n",
        root.display()
    );
    std::fs::write(&config, &open).unwrap();
    let startup = phux_config::parse_str(&open, std::path::Path::new("config.toml"))
        .unwrap()
        .share;
    let state = crate::state::SharedState::new();
    state.with_mut(|server| {
        let mut env = (*server.config().server_env).clone();
        env.share = startup;
        server.config_mut().server_env = std::sync::Arc::new(env);
    });
    let door = state.with(|server| server.federation().adopter().share().clone());
    let path = config.clone();
    door.set_config_reader(move || {
        let text = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
        phux_config::parse_str(&text, std::path::Path::new("config.toml"))
            .map(|config| (config.share, Vec::new()))
            .map_err(|error| error.to_string())
    });
    let tick = |state: &crate::state::SharedState| {
        for job in jobs(state) {
            scan_job(&job).unwrap();
        }
    };
    tick(&state);
    std::fs::write(root.join("secret"), b"two").unwrap();
    tick(&state);
    let database = crate::telemetry::state_dir().join("share").join("notes.db");
    let before = secret_shas(&root, &database);
    assert!(
        before
            .iter()
            .any(|sha| sha == &hex::encode(sha2::Sha256::digest(b"two"))),
        "the share was not scanning yet: {before:?}"
    );
    std::fs::write(
        &config,
        format!(
            "[share]\nenabled = true\nexcludes = [\"secret\"]\n\n[[share.entries]]\nname = \"notes\"\npath = \"{}\"\n",
            root.display()
        ),
    )
    .unwrap();
    std::fs::write(root.join("secret"), b"three").unwrap();
    tick(&state);
    let after = secret_shas(&root, &database);
    assert!(
        after
            .iter()
            .all(|sha| sha != &hex::encode(sha2::Sha256::digest(b"three"))),
        "scan journaled the excluded file: {after:?}"
    );
}

fn secret_shas(root: &Path, database: &Path) -> Vec<String> {
    let mut store = ShareStore::open(root, database).unwrap();
    let ShareAnswer::Changes { changes, .. } = store.poll_changes(0, 100).unwrap() else {
        panic!("changes");
    };
    changes
        .into_iter()
        .filter(|change| change.path == "secret")
        .map(|change| change.sha256)
        .collect()
}
