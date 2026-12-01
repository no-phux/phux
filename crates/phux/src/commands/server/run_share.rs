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
