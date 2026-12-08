use super::ShareViewCache;

#[test]
fn the_same_config_stamp_does_not_parse_again() {
    let mut cache = ShareViewCache::default();
    let mut loads = 0;
    assert_eq!(
        cache.get(7, || {
            loads += 1;
            1
        }),
        1
    );
    assert_eq!(
        cache.get(7, || {
            loads += 1;
            2
        }),
        1
    );
    assert_eq!(loads, 1);
    assert_eq!(
        cache.get(8, || {
            loads += 1;
            3
        }),
        3
    );
    assert_eq!(loads, 2);
}

#[test]
fn config_stamp_changes_when_an_extends_file_changes() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("base.toml");
    let root = dir.path().join("config.toml");
    std::fs::write(&base, "history-limit = 1\n").unwrap();
    std::fs::write(&root, "extends = [\"base.toml\"]\n").unwrap();
    let first = super::share_stamp::stamp(&root).expect("first stamp").stamp;
    std::fs::write(&base, "history-limit = 12\n").unwrap();
    let second = super::share_stamp::stamp(&root)
        .expect("second stamp")
        .stamp;
    assert_ne!(first, second, "the extends file is part of the stamp");
    assert_eq!(
        second,
        super::share_stamp::stamp(&root)
            .expect("stable stamp")
            .stamp
    );
}
