//! Safety rails: excludes, quotas, trash, roots, and the revision transaction.

use phux_protocol::share::{ShareAnswer, ShareCode, ShareRequest};
use phux_protocol::wire::frame::CommandResult;

use super::handle;
use super::test_fix::{Fix, answer, chunk, error_code as code, ls, read, write};

fn detail(answer: &ShareAnswer) -> Option<&str> {
    match answer {
        ShareAnswer::Error {
            detail: Some(detail),
            ..
        } => Some(detail),
        _ => None,
    }
}

#[test]
fn excluded_names_are_listed_and_refused_for_read_and_write() {
    let fix = Fix::new();
    std::fs::write(fix.root.join(".ENV"), b"secret").unwrap();
    std::fs::create_dir(fix.root.join("NODE_MODULES")).unwrap();
    std::fs::write(fix.root.join("NODE_MODULES").join("a"), b"x").unwrap();
    std::fs::create_dir(fix.root.join(".Venv.")).unwrap();
    std::fs::create_dir(fix.root.join("Target")).unwrap();
    std::fs::create_dir(fix.root.join("n\u{200c}ode_modules")).unwrap();
    std::fs::create_dir(fix.root.join(".git")).unwrap();
    std::fs::write(fix.root.join("notes.txt"), b"ok").unwrap();

    let ShareAnswer::Ls { entries, .. } = fix.run(ls("")) else {
        panic!("ls");
    };
    let names: Vec<_> = entries.iter().map(|entry| entry.name.as_str()).collect();
    for name in [
        ".ENV",
        "NODE_MODULES",
        ".Venv.",
        "Target",
        "n\u{200c}ode_modules",
        ".git",
    ] {
        assert!(names.contains(&name), "ls missing {name} in {names:?}");
    }

    for path in [
        ".ENV",
        "NODE_MODULES/a",
        ".Venv./x",
        "Target/x",
        "n\u{200c}ode_modules/x",
        ".git/config",
    ] {
        let read = fix.run(read(path));
        assert!(
            code(&read).is_some(),
            "read {path} should be refused: {read:?}"
        );
        let wrote = fix.run(write(path, b"no"));
        assert!(
            code(&wrote).is_some(),
            "write {path} should be refused: {wrote:?}"
        );
    }
    let ok = fix.run(write("kept.txt", b"yes"));
    assert!(
        matches!(ok, ShareAnswer::Write { staged: false, .. }),
        "{ok:?}"
    );
    let read = fix.run(read("kept.txt"));
    assert!(matches!(read, ShareAnswer::Read { .. }), "{read:?}");
}

#[test]
fn a_file_over_the_quota_is_too_large_and_names_the_limit() {
    let mut fix = Fix::new();
    fix.cfg.max_file_bytes = 4;
    let answer = fix.run(write("note", b"12345"));
    assert_eq!(code(&answer), Some(ShareCode::TooLarge));
    assert_eq!(detail(&answer), Some("file limit is 4 bytes"));
    assert!(!fix.root.join("note").exists());
    let ok = fix.run(write("note", b"1234"));
    assert!(matches!(ok, ShareAnswer::Write { .. }), "{ok:?}");
}

#[test]
fn a_share_over_the_quota_is_too_large_and_names_the_limit() {
    let mut fix = Fix::new();
    fix.cfg.max_share_bytes = 10;
    assert!(matches!(
        fix.run(write("a", b"123456")),
        ShareAnswer::Write { .. }
    ));
    let answer = fix.run(write("b", b"123456"));
    assert_eq!(code(&answer), Some(ShareCode::TooLarge));
    assert_eq!(detail(&answer), Some("share limit is 10 bytes"));
    assert!(!fix.root.join("b").exists());
}

#[test]
fn a_write_past_the_rate_is_too_large_and_names_the_limit() {
    let mut fix = Fix::new();
    fix.cfg.write_rate_bytes = 6;
    fix.cfg.write_rate_window_secs = 60;
    assert!(matches!(
        fix.run(write("a", b"1234")),
        ShareAnswer::Write { .. }
    ));
    let answer = fix.run(write("b", b"1234"));
    assert_eq!(code(&answer), Some(ShareCode::TooLarge));
    let text = detail(&answer).unwrap_or("");
    assert!(
        text.contains("write rate limit is 6 bytes per 60s"),
        "{text}"
    );
}

#[test]
fn rm_moves_a_file_to_trash_and_restore_puts_it_back() {
    let fix = Fix::new();
    assert!(matches!(
        fix.run(write("note", b"old")),
        ShareAnswer::Write { .. }
    ));
    let removed = fix.run(ShareRequest::Rm {
        path: "note".to_owned(),
        base_rev: None,
    });
    assert!(
        matches!(removed, ShareAnswer::Removed { .. }),
        "{removed:?}"
    );
    assert!(!fix.root.join("note").exists());
    let trash = fix.root.join(".phux-share").join("trash");
    let trashed = std::fs::read_dir(&trash).unwrap().count();
    assert_eq!(trashed, 1);
    let restored = fix.run(ShareRequest::Restore {
        path: "note".to_owned(),
    });
    assert!(
        matches!(restored, ShareAnswer::Restored { .. }),
        "{restored:?}"
    );
    assert_eq!(std::fs::read(fix.root.join("note")).unwrap(), b"old");
    let again = fix.run(ShareRequest::Restore {
        path: "note".to_owned(),
    });
    assert_eq!(code(&again), Some(ShareCode::Forbidden));
    assert_eq!(std::fs::read(fix.root.join("note")).unwrap(), b"old");
    let missing = fix.run(ShareRequest::Restore {
        path: "missing".to_owned(),
    });
    assert_eq!(code(&missing), Some(ShareCode::NotFound));
}

#[test]
fn restore_refuses_when_the_path_exists() {
    let fix = Fix::new();
    fix.run(write("note", b"old"));
    fix.run(ShareRequest::Rm {
        path: "note".to_owned(),
        base_rev: None,
    });
    fix.run(write("note", b"new"));
    let answer = fix.run(ShareRequest::Restore {
        path: "note".to_owned(),
    });
    assert_eq!(code(&answer), Some(ShareCode::Forbidden));
    assert_eq!(std::fs::read(fix.root.join("note")).unwrap(), b"new");
}

#[test]
fn a_zero_trash_ttl_drops_the_file_on_the_next_open() {
    let mut fix = Fix::new();
    fix.cfg.trash_ttl_secs = 0;
    fix.run(write("note", b"old"));
    fix.run(ShareRequest::Rm {
        path: "note".to_owned(),
        base_rev: None,
    });
    let trash = fix.root.join(".phux-share").join("trash");
    assert_eq!(std::fs::read_dir(&trash).unwrap().count(), 1);
    let _ = fix.run(ls(""));
    assert_eq!(std::fs::read_dir(&trash).unwrap().count(), 0);
    let answer = fix.run(ShareRequest::Restore {
        path: "note".to_owned(),
    });
    assert_eq!(code(&answer), Some(ShareCode::NotFound));
}

#[test]
fn a_publish_failure_rolls_the_revision_and_the_sequence_back_together() {
    let fix = Fix::new();
    let first = fix.run(write("note", b"old"));
    let ShareAnswer::Write { rev, seq, .. } = first else {
        panic!("{first:?}");
    };
    assert_eq!((rev, seq), (1, 1));
    super::db::fail_publish(true);
    let failed = fix.run(write("note", b"new"));
    super::db::fail_publish(false);
    assert_eq!(code(&failed), Some(ShareCode::Forbidden));
    let db = fix.state.join("share").join("notes.db");
    let conn = rusqlite::Connection::open(db).unwrap();
    let stored: i64 = conn
        .query_row("SELECT rev FROM files WHERE path = 'note'", [], |row| {
            row.get(0)
        })
        .unwrap();
    let meta: i64 = conn
        .query_row("SELECT seq FROM meta", [], |row| row.get(0))
        .unwrap();
    assert_eq!((stored, meta), (1, 1));
}

#[test]
fn a_remove_failure_rolls_the_delete_and_the_sequence_back_together() {
    let fix = Fix::new();
    fix.run(write("note", b"old"));
    super::db::fail_remove(true);
    let failed = fix.run(ShareRequest::Rm {
        path: "note".to_owned(),
        base_rev: None,
    });
    super::db::fail_remove(false);
    assert_eq!(code(&failed), Some(ShareCode::Forbidden));
    assert_eq!(std::fs::read(fix.root.join("note")).unwrap(), b"old");
    let db = fix.state.join("share").join("notes.db");
    let conn = rusqlite::Connection::open(db).unwrap();
    let stored: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM files WHERE path = 'note'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let meta: i64 = conn
        .query_row("SELECT seq FROM meta", [], |row| row.get(0))
        .unwrap();
    assert_eq!((stored, meta), (1, 1));
}

#[test]
fn open_removes_an_orphaned_temp_including_a_folded_name() {
    let fix = Fix::new();
    let orphan = fix.root.join(format!(".PHUX-TMP-{}-77", u32::MAX));
    std::fs::write(&orphan, b"orphan").unwrap();
    let _ = fix.run(ls(""));
    assert!(!orphan.exists());
}

#[test]
fn an_expired_stage_frees_its_quota() {
    let mut fix = Fix::new();
    fix.cfg.max_share_bytes = 10;
    let id = "4a8ca9499da140a8900219469c5f2fa1";
    let staged = fix.run(chunk("held", Some(id), 0, b"123456", false));
    assert!(
        matches!(staged, ShareAnswer::Write { staged: true, .. }),
        "{staged:?}"
    );
    let blocked = fix.run(write("other", b"123456"));
    assert_eq!(code(&blocked), Some(ShareCode::TooLarge), "{blocked:?}");
    super::backdate_parked_stages(&fix.state, "notes");
    let freed = fix.run(write("other", b"123456"));
    assert!(
        matches!(freed, ShareAnswer::Write { staged: false, .. }),
        "an hour-old stage must leave the quota: {freed:?}"
    );
}

#[test]
fn one_actor_cannot_hold_more_than_eight_live_stages() {
    let fix = Fix::new();
    for index in 0..8 {
        let id = format!("{index:032x}");
        let staged = fix.run(chunk(&format!("s{index}"), Some(&id), 0, b"x", false));
        assert!(
            matches!(staged, ShareAnswer::Write { staged: true, .. }),
            "{index}: {staged:?}"
        );
    }
    let ninth = fix.run(chunk(
        "s8",
        Some("ffffffffffffffffffffffffffffffff"),
        0,
        b"x",
        false,
    ));
    assert_eq!(code(&ninth), Some(ShareCode::Forbidden), "{ninth:?}");
    let other = handle(
        &fix.cfg,
        &fix.state,
        "notes",
        chunk(
            "theirs",
            Some("eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee"),
            0,
            b"y",
            false,
        ),
        "someone-else",
    );
    let answer = answer(other);
    assert!(
        matches!(answer, ShareAnswer::Write { staged: true, .. }),
        "another actor still has a stage slot: {answer:?}"
    );
}

#[test]
fn continuing_a_stage_does_not_count_those_bytes_twice() {
    let mut fix = Fix::new();
    fix.cfg.max_share_bytes = 10;
    let id = "4a8ca9499da140a8900219469c5f2fa1";
    let staged = fix.run(chunk("note", Some(id), 0, b"123456", false));
    assert!(
        matches!(staged, ShareAnswer::Write { staged: true, .. }),
        "{staged:?}"
    );
    let published = fix.run(chunk("note", Some(id), 6, b"7890", true));
    assert!(
        matches!(
            published,
            ShareAnswer::Write {
                staged: false,
                size: 10,
                ..
            }
        ),
        "the staged six bytes are already inside the ten: {published:?}"
    );
    assert_eq!(std::fs::read(fix.root.join("note")).unwrap(), b"1234567890");
}

#[test]
fn a_missing_root_under_a_symlink_opens() {
    let owned = crate::test_support::share_test_scratch();
    let scratch = owned.path();
    let real = scratch.join("real");
    std::fs::create_dir_all(&real).unwrap();
    let link = scratch.join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let missing = link.join("notes");
    assert!(phux_beneath::open_nofollow_absolute(&missing).is_err());
    let resolved = phux_config::resolve_share_root(&missing.display().to_string()).unwrap();
    assert!(resolved.starts_with(real.canonicalize().unwrap()));
    let cfg = phux_config::ShareCfg {
        enabled: true,
        entries: vec![phux_config::ShareEntry {
            name: "notes".to_owned(),
            path: missing.display().to_string(),
            joined: phux_config::JoinedAccess::Rw,
            exclude: Vec::new(),
        }],
        ..phux_config::ShareCfg::default()
    };
    let state = scratch.join("state");
    let answer = handle(
        &cfg,
        &state,
        "notes",
        write("note", b"through-link"),
        "link-cred",
    );
    assert!(matches!(answer, CommandResult::OkWith(_)), "{answer:?}");
    assert_eq!(
        std::fs::read(resolved.join("note")).unwrap(),
        b"through-link"
    );
}
