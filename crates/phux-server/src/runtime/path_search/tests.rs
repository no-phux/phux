use super::*;
use std::fs;
#[cfg(target_os = "linux")]
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt as _, symlink};

#[test]
fn browse_lists_files_dirs_and_symlinks_without_descending() {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("src")).unwrap();
    fs::write(temp.path().join("src/nested.rs"), "").unwrap();
    fs::write(temp.path().join("file with spaces"), "").unwrap();
    symlink(temp.path().join("src"), temp.path().join("alias")).unwrap();
    let result = PathIndex::default().query(temp.path(), "", false).unwrap();
    assert_eq!(result.hits.len(), 3);
    assert!(!result.truncated);
    assert!(
        result
            .hits
            .iter()
            .any(|item| item.path.ends_with("file with spaces") && !item.is_dir)
    );
    assert!(
        result
            .hits
            .iter()
            .any(|item| item.path.ends_with("src") && item.is_dir)
    );
    assert!(
        result
            .hits
            .iter()
            .any(|item| item.path.ends_with("alias") && item.is_symlink && item.is_dir)
    );
}

#[test]
fn fuzzy_search_finds_a_descendant_and_reuses_the_snapshot() {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("src")).unwrap();
    fs::write(temp.path().join("src/remote_picker.rs"), "").unwrap();
    let index = PathIndex::default();
    let first = index.query(temp.path(), "rpr", true).unwrap();
    assert!(!first.from_cache);
    assert_eq!(first.hits.len(), 1);
    let second = index.query(temp.path(), "picker", true).unwrap();
    assert!(second.from_cache);
    assert_eq!(second.hits, first.hits);
}

#[test]
fn symlink_cycles_are_not_descended() {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("src")).unwrap();
    symlink(temp.path(), temp.path().join("src/again")).unwrap();
    let result = PathIndex::default()
        .query(temp.path(), "again", true)
        .unwrap();
    assert_eq!(result.hits.len(), 1);
    assert!(result.hits[0].is_symlink);
}

#[test]
fn paths_keep_the_requested_spelling() {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("real")).unwrap();
    fs::write(temp.path().join("real/file"), "").unwrap();
    symlink(temp.path().join("real"), temp.path().join("alias")).unwrap();
    let result = PathIndex::default()
        .query(&temp.path().join("alias"), "", false)
        .unwrap();
    assert_eq!(result.hits[0].path, temp.path().join("alias/file"));
}

#[test]
fn changed_symlink_target_invalidates_cached_root() {
    let temp = tempfile::tempdir().unwrap();
    let first = temp.path().join("first");
    let second = temp.path().join("second");
    fs::create_dir(&first).unwrap();
    fs::create_dir(&second).unwrap();
    fs::write(first.join("one"), "").unwrap();
    fs::write(second.join("two"), "").unwrap();
    let alias = temp.path().join("alias");
    symlink(&first, &alias).unwrap();
    let index = PathIndex::default();
    assert_eq!(index.query(&alias, "one", true).unwrap().hits.len(), 1);
    fs::remove_file(&alias).unwrap();
    symlink(&second, &alias).unwrap();
    let result = index.query(&alias, "two", true).unwrap();
    assert_eq!(result.hits.len(), 1);
    assert!(!result.from_cache);
}

#[cfg(target_os = "linux")]
#[test]
fn linux_paths_keep_non_utf8_bytes() {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("real")).unwrap();
    fs::write(
        temp.path()
            .join("real")
            .join(std::ffi::OsStr::from_bytes(b"bad\xff")),
        "",
    )
    .unwrap();
    symlink(temp.path().join("real"), temp.path().join("alias")).unwrap();
    let result = PathIndex::default()
        .query(&temp.path().join("alias"), "", false)
        .unwrap();
    assert_eq!(result.hits.len(), 1);
    assert_eq!(
        result.hits[0].path.as_os_str().as_bytes(),
        temp.path()
            .join("alias")
            .join(std::ffi::OsStr::from_bytes(b"bad\xff"))
            .as_os_str()
            .as_bytes()
    );
}

#[test]
fn result_limit_is_visible_and_hidden_entries_are_searchable() {
    let temp = tempfile::tempdir().unwrap();
    for index in 0..110 {
        fs::write(temp.path().join(format!("match-{index:03}")), "").unwrap();
    }
    fs::write(temp.path().join(".hidden-match"), "").unwrap();
    let index = PathIndex::default();
    let result = index.query(temp.path(), "match", true).unwrap();
    assert_eq!(result.hits.len(), MAX_RESULTS);
    assert!(result.truncated);
    assert_eq!(
        index
            .query(temp.path(), ".hidden", true)
            .unwrap()
            .hits
            .len(),
        1
    );
}

#[test]
fn local_browse_uses_literal_name_filter_and_absolute_paths() {
    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join("abc.txt"), "").unwrap();
    fs::write(temp.path().join("a_b_c.txt"), "").unwrap();
    let index = PathIndex::default();
    let browse = query_local("~", "abc", false, Some(temp.path()), &index).unwrap();
    assert_eq!(browse.root, temp.path().to_str().unwrap());
    assert_eq!(
        browse.parent.as_deref(),
        temp.path().parent().and_then(Path::to_str)
    );
    assert_eq!(browse.rows.len(), 1);
    assert_eq!(
        browse.rows[0].path,
        temp.path().join("abc.txt").to_str().unwrap()
    );
    assert_eq!(browse.status, PathStatus::Complete);
    let search = query_local("~", "abc", true, Some(temp.path()), &index).unwrap();
    assert_eq!(search.rows.len(), 2);
}

#[test]
fn local_query_refuses_missing_root_and_relative_path() {
    let temp = tempfile::tempdir().unwrap();
    let index = PathIndex::default();
    assert_eq!(
        query_local(
            temp.path().join("missing").to_str().unwrap(),
            "a",
            true,
            None,
            &index
        )
        .unwrap_err()
        .code,
        PathErrorCode::NotFound
    );
    assert_eq!(
        query_local("src", "a", false, None, &index)
            .unwrap_err()
            .code,
        PathErrorCode::Other
    );
}

#[test]
fn local_query_never_renders_non_utf8_filename_as_insertable() {
    let temp = tempfile::tempdir().unwrap();
    let index = PathIndex::default();
    fs::write(temp.path().join("safe"), "").unwrap();
    #[cfg(target_os = "linux")]
    fs::write(
        temp.path().join(std::ffi::OsStr::from_bytes(b"bad\xff")),
        "",
    )
    .unwrap();
    let listing = query_local(temp.path().to_str().unwrap(), "", false, None, &index).unwrap();
    assert_eq!(listing.rows.len(), 1);
    assert!(listing.rows[0].path.ends_with("/safe"));
}

#[test]
fn inaccessible_root_is_a_typed_refusal_instead_of_an_empty_listing() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("private");
    fs::create_dir(&root).unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o000)).unwrap();
    let privileged = fs::read_dir(&root).is_ok();
    let result = query_local(
        root.to_str().unwrap(),
        "",
        false,
        None,
        &PathIndex::default(),
    );
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    if !privileged {
        assert_eq!(result.unwrap_err().code, PathErrorCode::PermissionDenied);
    }
}

#[test]
fn depth_bound_reports_a_partial_search() {
    let temp = tempfile::tempdir().unwrap();
    let mut child = temp.path().to_path_buf();
    for _ in 0..=MAX_DEPTH {
        child.push("next");
        fs::create_dir(&child).unwrap();
    }
    let result = PathIndex::default()
        .query(temp.path(), "next", true)
        .unwrap();
    assert!(result.truncated);
}
