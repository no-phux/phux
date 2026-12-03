use super::{ShareViewCache, read_share_config};

#[test]
fn the_share_config_reader_reloads_when_the_file_changes() {
    let dir = tempfile::tempdir().expect("temp");
    let path = dir.path().join("config.toml");
    std::fs::write(
        &path,
        "[share]\nenabled = true\n\n[[share.entries]]\nname = \"notes\"\npath = \"/tmp/notes\"\n",
    )
    .expect("write");
    let cache = std::sync::Mutex::new(ShareViewCache::default());
    let first = read_share_config(&cache, &path).expect("first read");
    let only = super::run_share_cfg::read_share_cfg(&cache, &path).expect("share half");
    assert_eq!(only.entries[0].name, first.0.entries[0].name);
    assert_eq!(first.0.entries[0].joined, phux_config::JoinedAccess::Rw);
    std::fs::write(
        &path,
        "[share]\nenabled = true\n\n[[share.entries]]\nname = \"notes\"\npath = \"/tmp/notes\"\njoined = \"none\"\n",
    )
    .expect("rewrite");
    let second = read_share_config(&cache, &path).expect("reload");
    assert_eq!(
        second.0.entries[0].joined,
        phux_config::JoinedAccess::None,
        "a changed config must not keep the cached share table"
    );
}

#[test]
fn a_same_length_edit_at_the_same_mtime_reloads() {
    let dir = tempfile::tempdir().expect("temp");
    let path = dir.path().join("config.toml");
    let rw = "[share]\nenabled = true\n\n[[share.entries]]\nname = \"notes\"\npath = \"/tmp/notes\"\njoined = \"rw\"\n";
    let ro = "[share]\nenabled = true\n\n[[share.entries]]\nname = \"notes\"\npath = \"/tmp/notes\"\njoined = \"ro\"\n";
    assert_eq!(rw.len(), ro.len(), "the edit must not change the length");
    std::fs::write(&path, rw).expect("write");
    let cache = std::sync::Mutex::new(ShareViewCache::default());
    let first = read_share_config(&cache, &path).expect("first");
    assert_eq!(first.0.entries[0].joined, phux_config::JoinedAccess::Rw);
    let mtime = std::fs::metadata(&path)
        .expect("meta")
        .modified()
        .expect("mtime");
    std::fs::write(&path, ro).expect("rewrite");
    std::fs::File::options()
        .write(true)
        .open(&path)
        .expect("open")
        .set_modified(mtime)
        .expect("restore mtime");
    let second = read_share_config(&cache, &path).expect("reload");
    assert_eq!(
        second.0.entries[0].joined,
        phux_config::JoinedAccess::Ro,
        "a same-length edit at the same mtime must reload"
    );
}

#[test]
fn an_unchanged_share_config_keeps_its_stamp() {
    let dir = tempfile::tempdir().expect("temp");
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "[share]\nenabled = true\n").expect("write");
    let first = super::share_stamp::stamp(&path).expect("first stamp");
    let second = super::share_stamp::stamp(&path).expect("second stamp");
    assert_eq!(
        first.stamp, second.stamp,
        "reading an unchanged file must not move the stamp"
    );
}

#[test]
fn a_matching_identity_reloads_when_the_bytes_change() {
    let dir = tempfile::tempdir().expect("temp");
    let path = dir.path().join("config.toml");
    let rw = "[share]\nenabled = true\n\n[[share.entries]]\nname = \"notes\"\npath = \"/tmp/notes\"\njoined = \"rw\"\n";
    let ro = "[share]\nenabled = true\n\n[[share.entries]]\nname = \"notes\"\npath = \"/tmp/notes\"\njoined = \"ro\"\n";
    assert_eq!(rw.len(), ro.len(), "the edit must not change the length");
    std::fs::write(&path, rw).expect("write");
    let cache = std::sync::Mutex::new(ShareViewCache::default());
    let first = read_share_config(&cache, &path).expect("first");
    assert_eq!(first.0.entries[0].joined, phux_config::JoinedAccess::Rw);
    std::fs::write(&path, ro).expect("rewrite");
    // The rewrite moves ctime. Pin the stored identity to the file's identity
    // now, with a stamp that ignores content, so this reload depends on the hash.
    super::share_stamp::pin_identity_to_current_metadata(&path);
    let pinned = super::share_stamp::observed_stamp(&path);
    cache.lock().expect("cache").stamp = Some(pinned);
    let second = read_share_config(&cache, &path).expect("reload");
    assert_eq!(
        second.0.entries[0].joined,
        phux_config::JoinedAccess::Ro,
        "the same identity must reload when the bytes change"
    );
}

#[test]
fn an_oversized_share_config_is_unreadable() {
    let dir = tempfile::tempdir().expect("temp");
    let path = dir.path().join("config.toml");
    let cap = usize::try_from(phux_config::SHARE_CONFIG_STAMP_MAX_BYTES).expect("cap fits");
    let mut body = String::from("[share]\nenabled = true\n");
    body.push_str(&" ".repeat(cap + 1 - body.len()));
    std::fs::write(&path, body).expect("write");
    let cache = std::sync::Mutex::new(ShareViewCache::default());
    let result = read_share_config(&cache, &path);
    assert!(
        result.is_err(),
        "a config larger than the stamp cap is unreadable, got {result:?}"
    );
}

#[test]
fn a_cache_miss_bounds_an_extends_file() {
    let dir = tempfile::tempdir().expect("temp");
    let base = dir.path().join("base.toml");
    let root = dir.path().join("config.toml");
    // Small enough for the stamp read. The hook then grows it past the cap
    // so the failure is the cache-miss re-read in `read_share_config`.
    std::fs::write(&base, "# layer\n").expect("base");
    std::fs::write(
        &root,
        "extends = [\"base.toml\"]\n\n[share]\nenabled = true\n",
    )
    .expect("root");
    let cap = usize::try_from(phux_config::SHARE_CONFIG_STAMP_MAX_BYTES).expect("cap");
    super::share_stamp::before_share_parse(move || {
        std::fs::write(&base, " ".repeat(cap + 1)).expect("grow past the cap");
    });
    let cache = std::sync::Mutex::new(ShareViewCache::default());
    let result = read_share_config(&cache, &root);
    assert!(
        result.is_err(),
        "an extends file past the cap must fail closed through read_share_config"
    );
}

#[cfg(unix)]
#[test]
fn a_fifo_share_config_is_unreadable() {
    use std::os::unix::fs::FileTypeExt as _;

    let dir = tempfile::tempdir().expect("temp");
    let path = dir.path().join("config.toml");
    let status = std::process::Command::new("mkfifo")
        .arg(&path)
        .status()
        .expect("mkfifo");
    assert!(status.success(), "mkfifo");
    assert!(
        std::fs::metadata(&path)
            .expect("fifo metadata")
            .file_type()
            .is_fifo(),
        "the fixture must be a fifo"
    );
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let cache = std::sync::Mutex::new(ShareViewCache::default());
        let failed = read_share_config(&cache, &path).is_err();
        let _ = tx.send(failed);
    });
    let failed = rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap_or_else(|err| {
            panic!("a fifo must fail closed without a blocking read: {err}");
        });
    assert!(failed, "a fifo share config is unreadable");
}
