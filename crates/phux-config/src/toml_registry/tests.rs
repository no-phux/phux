//! Unit tests for comment-preserving machine-registry edits.

use super::{tables_mut, validate_fingerprint};
use toml_edit::{DocumentMut, TableLike};

#[cfg(unix)]
#[test]
fn symlink_and_real_path_writers_cannot_interleave_during_publication() {
    let dir = tempfile::tempdir().expect("tempdir");
    let real = dir.path().join("real.toml");
    let alias = dir.path().join("config.toml");
    std::os::unix::fs::symlink(&real, &alias).expect("symlink");
    let raw =
        "[[remote]]\nname='a'\nendpoint='ssh://a'\n[[remote]]\nname='b'\nendpoint='ssh://b'\n";
    for (outer, competing) in [(&alias, &real), (&real, &alias)] {
        std::fs::write(&real, raw).expect("seed");
        let nested_succeeded = std::rc::Rc::new(std::cell::Cell::new(false));
        let observed = nested_succeeded.clone();
        let competing = competing.clone();
        crate::document::BEFORE_PUBLISH.with(|slot| {
            *slot.borrow_mut() = Some(Box::new(move || {
                observed
                    .set(super::remove_machine_entry(&competing, "remote", "b", "ssh://b").is_ok());
            }));
        });
        super::remove_machine_entry(outer, "remote", "a", "ssh://a").expect("outer forget");
        assert!(
            !nested_succeeded.get(),
            "alias writer committed after the other writer's checked publication"
        );
        let after = std::fs::read_to_string(&real).expect("read");
        assert!(after.contains("name='b'"));
        assert!(!after.contains("name='a'"));
        assert!(
            std::fs::symlink_metadata(&alias)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        // The refused writer can refresh and retry after the owner commits.
        super::remove_machine_entry(&alias, "remote", "b", "ssh://b").expect("retry");
        assert!(!std::fs::read_to_string(&real).unwrap().contains("name='b'"));
    }
}

#[cfg(unix)]
#[test]
fn dangling_registry_symlink_is_refused_without_replacing_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let real = dir.path().join("missing.toml");
    let alias = dir.path().join("config.toml");
    std::os::unix::fs::symlink(&real, &alias).expect("symlink");
    assert!(
        super::edit_document(&alias).is_err(),
        "a dangling alias must not become a separate transaction target"
    );
    assert!(
        std::fs::symlink_metadata(&alias)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(!real.exists());
}

#[cfg(unix)]
#[test]
fn missing_registry_through_parent_alias_retains_one_transaction_target() {
    let dir = tempfile::tempdir().expect("tempdir");
    let real = dir.path().join("real");
    std::fs::create_dir(&real).expect("real parent");
    let alias = dir.path().join("alias");
    std::os::unix::fs::symlink(&real, &alias).expect("parent alias");
    let path = real.join("nested/config.toml");
    let aliased_path = alias.join("nested/config.toml");
    let mut first = super::edit_document(&aliased_path).expect("new aliased registry");
    assert!(super::edit_document(&path).is_err(), "real path contends");
    first["first"] = toml_edit::value(1);
    first.commit().expect("publish");
    let second = super::edit_document(&path).expect("released after publication");
    assert_eq!(second["first"].as_integer(), Some(1));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        std::fs::read_to_string(&aliased_path).unwrap()
    );
}

#[test]
fn transaction_lock_covers_read_modify_publish_and_releases_on_drop() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    let mut first = super::edit_document(&path).expect("first transaction");
    assert!(
        super::edit_document(&path).is_err(),
        "second writer cannot read under first writer's lock"
    );
    first["first"] = toml_edit::value(1);
    first.commit().expect("publish first");
    let mut second = super::edit_document(&path).expect("lock released");
    assert_eq!(second["first"].as_integer(), Some(1));
    second["second"] = toml_edit::value(2);
    second.commit().expect("publish second");
    let third = super::edit_document(&path).expect("third transaction");
    std::fs::write(&path, "# external edit\n").expect("noncooperating editor");
    assert!(
        third.commit().is_err(),
        "observed external changes are refused"
    );
    assert_eq!(
        std::fs::read_to_string(path).expect("preserved"),
        "# external edit\n"
    );
}

/// An operator's comments survive, a symlinked config is written
/// through (link and mode intact), and no temp file is left behind.
#[cfg(unix)]
#[test]
fn commit_preserves_comments_symlinks_and_mode() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().expect("tempdir");
    let real = dir.path().join("dotfiles").join("phux.toml");
    std::fs::create_dir_all(real.parent().unwrap()).expect("dotfiles dir");
    std::fs::write(&real, "# my notes\n[defaults]\nshell = \"fish\"\n").expect("seed");
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).expect("mode");
    let link = dir.path().join("config.toml");
    std::os::unix::fs::symlink(&real, &link).expect("symlink");

    let mut edit = super::edit_document(&link).expect("parse");
    tables_mut(&mut edit, "remote")
        .expect("array")
        .push(toml_edit::Table::new());
    edit.commit().expect("write through symlink");

    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    let back = std::fs::read_to_string(&real).expect("read target");
    assert!(back.contains("# my notes") && back.contains("shell = \"fish\""));
    assert!(back.contains("[[remote]]"));
    assert_eq!(
        std::fs::metadata(&real).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let leftovers = std::fs::read_dir(real.parent().unwrap())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
        .count();
    assert_eq!(leftovers, 0);
}

/// `upsert_machine` appends when the lookup finds nothing and rewrites in
/// place otherwise; `set_or_remove` clears a field the rewrite omits.
#[test]
fn upsert_appends_then_rewrites_in_place_clearing_omitted_fields() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "# keep me\n[[remote]]\nname = \"a\"\n").expect("seed");
    let fill = |endpoint: &str, token: Option<&str>| {
        let endpoint = endpoint.to_owned();
        let token = token.map(str::to_owned);
        move |table: &mut dyn TableLike| {
            table.insert("name", toml_edit::value("b"));
            table.insert("endpoint", toml_edit::value(endpoint));
            super::set_or_remove(table, "token-file", token);
        }
    };
    super::upsert_machine(&path, "remote", || Ok(None), fill("ssh://b", Some("/t")))
        .expect("append");
    super::upsert_machine(&path, "remote", || Ok(Some(1)), fill("ssh://c", None)).expect("rewrite");
    let mut doc: DocumentMut = std::fs::read_to_string(&path)
        .expect("read")
        .parse()
        .expect("parse");
    assert!(doc.to_string().starts_with("# keep me"));
    let tables = tables_mut(&mut doc, "remote").expect("array");
    assert_eq!(tables.len(), 2, "rewritten, not appended");
    assert_eq!(super::machine_indices(&tables, "b", "ssh://c"), vec![1]);
    assert!(tables.get(1).expect("b").get("token-file").is_none());
    assert!(super::upsert_machine(&path, "remote", || Err("lookup".to_owned()), |_| {}).is_err());
    super::remove_machine_entry(&path, "remote", "b", "ssh://c").expect("remove");
    let after = std::fs::read_to_string(&path).expect("read");
    assert!(!after.contains("ssh://c") && after.contains("name = \"a\""));
}

#[test]
fn shared_validators_keep_each_registry_s_wording() {
    assert_eq!(
        super::reject_duplicate_names(["a", "b", "a"], "satellite"),
        Err("duplicate satellite name 'a'".to_owned())
    );
    assert_eq!(super::reject_duplicate_names(["a", "b"], "remote"), Ok(()));
    assert_eq!(super::plain_machine_name("  mini "), Some("mini"));
    for bad in ["", "  ", "a/b", "a:b"] {
        assert_eq!(super::plain_machine_name(bad), None, "{bad:?}");
    }
    let err =
        super::validate_token_file(std::path::Path::new("rel"), "satellite").expect_err("relative");
    assert_eq!(
        err,
        "satellite token-file must be an absolute path (got rel)"
    );
    assert!(super::validate_token_file(std::path::Path::new(""), "remote").is_err());
    assert!(super::validate_token_file(std::path::Path::new("/abs"), "remote").is_ok());
}

#[test]
fn fingerprint_accepts_both_shapes_pair_prints() {
    let bare = "ab".repeat(32);
    assert_eq!(validate_fingerprint(&bare, "remote").as_deref(), Ok(&*bare));
    let colon = (0..32).map(|_| "AB").collect::<Vec<_>>().join(":");
    assert!(validate_fingerprint(&colon, "remote").is_ok());
    // Surrounding whitespace from a paste is trimmed, not rejected.
    assert!(validate_fingerprint(&format!("  {bare}\n"), "remote").is_ok());
}

#[test]
fn fingerprint_rejects_a_truncated_paste() {
    // 63 digits — the classic one-character-short copy.
    let short = "a".repeat(63);
    assert!(validate_fingerprint(&short, "remote").is_err());
    assert!(validate_fingerprint("", "remote").is_err());
    assert!(validate_fingerprint(&"z".repeat(64), "remote").is_err());
    // The message must name which registry rejected it.
    let err = validate_fingerprint("nope", "satellite").expect_err("reject");
    assert!(err.starts_with("satellite cert-fingerprint"), "got {err}");
}

/// Another holder of the registry lock (another phux, or a child that
/// inherited it while being spawned) is waited out, not reported as busy.
#[test]
fn a_briefly_held_lock_is_waited_for() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "").expect("seed");
    let held = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.path().join("config.toml.registry.lock"))
        .expect("lock file");
    held.lock().expect("hold the lock");
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        drop(held);
    });
    let edit = super::edit_document(&path).expect("waits for the holder");
    edit.commit().expect("publish");
    release.join().expect("released");
}

#[test]
fn inline_table_arrays_support_upsert_edit_remove_and_preserve_comments() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    let seed = "\
# keep header
remote = [
  # first entry
  { name = \"a\", endpoint = \"ssh://a\" },
]
";
    std::fs::write(&path, seed).expect("seed");
    let fill = |name: &str, endpoint: &str, token: Option<&str>| {
        let name = name.to_owned();
        let endpoint = endpoint.to_owned();
        let token = token.map(str::to_owned);
        move |table: &mut dyn TableLike| {
            table.insert("name", toml_edit::value(name));
            table.insert("endpoint", toml_edit::value(endpoint));
            super::set_or_remove(table, "token-file", token);
        }
    };

    super::upsert_machine(
        &path,
        "remote",
        || Ok(None),
        fill("b", "ssh://b", Some("/t")),
    )
    .expect("append to inline array");
    let after_append = std::fs::read_to_string(&path).expect("read after append");
    assert!(
        after_append.contains("# keep header")
            && after_append.matches("# first entry").count() == 1,
        "comments must stay intact and not duplicate:\n{after_append}"
    );
    let parsed = crate::parse_with_defaults(&after_append, &path).expect("valid config");
    assert_eq!(parsed.remote.len(), 2);
    assert_eq!(parsed.remote[1].name, "b");
    assert_eq!(
        parsed.remote[1].token_file.as_deref(),
        Some(std::path::Path::new("/t"))
    );

    super::upsert_machine(&path, "remote", || Ok(Some(1)), fill("b", "ssh://c", None))
        .expect("rewrite inline entry");
    let after_rewrite = std::fs::read_to_string(&path).expect("read after rewrite");
    let parsed = crate::parse_with_defaults(&after_rewrite, &path).expect("valid config");
    assert_eq!(parsed.remote.len(), 2);
    assert_eq!(parsed.remote[1].endpoint, "ssh://c");
    assert!(parsed.remote[1].token_file.is_none());

    super::remove_machine_entry(&path, "remote", "b", "ssh://c").expect("remove b");
    super::remove_machine_entry(&path, "remote", "a", "ssh://a").expect("remove a");
    let after_clear = std::fs::read_to_string(&path).expect("read after clear");
    let parsed = crate::parse_with_defaults(&after_clear, &path).expect("empty array parses");
    assert!(parsed.remote.is_empty(), "{after_clear}");
    assert!(
        !after_clear.contains("[,]"),
        "removing the last entry must not leave a dangling comma:\n{after_clear}"
    );

    // Empty inline array accepts appends too.
    super::upsert_machine(&path, "remote", || Ok(None), fill("c", "ssh://d", None))
        .expect("append to empty inline array");
    let after_readd = std::fs::read_to_string(&path).expect("read after readd");
    let parsed = crate::parse_with_defaults(&after_readd, &path).expect("valid config");
    assert_eq!(parsed.remote.len(), 1);
    assert_eq!(parsed.remote[0].name, "c");
}

#[test]
fn non_table_inline_arrays_and_scalars_are_rejected() {
    for raw in [
        "remote = [\"not-a-table\"]\n",
        "remote = [{ name = \"a\" }, 42]\n",
        "remote = \"scalar\"\n",
        "[remote]\nname = \"a\"\n",
    ] {
        let mut doc: DocumentMut = raw.parse().expect("valid toml");
        assert!(super::table_entries(&doc, "remote").is_none(), "{raw}");
        let err = tables_mut(&mut doc, "remote").expect_err("must reject non-table-array");
        assert_eq!(err, "`remote` must be an array of tables", "{raw}");
        assert_eq!(doc.to_string(), raw, "failed lookup must not mutate doc");
    }
}
