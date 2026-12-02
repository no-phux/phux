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
