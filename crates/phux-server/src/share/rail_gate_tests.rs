//! Edit, move, grep, and remove use the same rails as a write.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use phux_protocol::share::{ShareAnswer, ShareChangeOp, ShareCode, ShareRequest};
use phux_protocol::wire::frame::CommandResult;
use sha2::Digest;
use tokio_util::sync::CancellationToken;

use super::{handle, take_pooled};

static N: AtomicU64 = AtomicU64::new(0);

struct Fix {
    dir: std::path::PathBuf,
    root: std::path::PathBuf,
    state: std::path::PathBuf,
    cfg: phux_config::ShareCfg,
    cred: String,
}

impl Fix {
    fn new() -> Self {
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("phux-share-gate-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("notes");
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let cfg = phux_config::ShareCfg {
            enabled: true,
            entries: vec![phux_config::ShareEntry {
                name: "notes".to_owned(),
                path: root.display().to_string(),
                joined: phux_config::JoinedAccess::Rw,
                exclude: Vec::new(),
            }],
            ..phux_config::ShareCfg::default()
        };
        Self {
            state: dir.join("state"),
            cred: format!("gate-{n}"),
            dir,
            root,
            cfg,
        }
    }

    fn run(&self, request: ShareRequest) -> ShareAnswer {
        match handle(&self.cfg, &self.state, "notes", request, &self.cred) {
            CommandResult::OkWith(phux_protocol::wire::frame::CommandValue::Json(text)) => {
                serde_json::from_str(&text).unwrap()
            }
            other => panic!("{other:?}"),
        }
    }
}

impl Drop for Fix {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn code_detail(answer: &ShareAnswer) -> Option<(ShareCode, Option<&str>)> {
    match answer {
        ShareAnswer::Error { code, detail, .. } => Some((*code, detail.as_deref())),
        _ => None,
    }
}

#[test]
fn an_edit_honours_the_file_limit_the_quota_and_the_rate() {
    let mut fix = Fix::new();
    let wrote = fix.run(ShareRequest::Write {
        path: "note".to_owned(),
        if_absent: false,
        idempotency_key: None,
        upload_id: None,
        offset: 0,
        data: b"ab".to_vec(),
        end: true,
        base_rev: None,
    });
    assert!(
        matches!(wrote, ShareAnswer::Write { staged: false, .. }),
        "{wrote:?}"
    );

    fix.cfg.max_file_bytes = 4;
    let limited = fix.run(edit("note", b"ab", b"hello"));
    assert_eq!(
        code_detail(&limited),
        Some((ShareCode::TooLarge, Some("file limit is 4 bytes"))),
        "{limited:?}"
    );
    assert_eq!(std::fs::read(fix.root.join("note")).unwrap(), b"ab");

    fix.cfg.max_file_bytes = phux_config::DEFAULT_SHARE_FILE_BYTES;
    fix.cfg.write_rate_bytes = 3;
    let rated = fix.run(edit("note", b"ab", b"wxyz"));
    assert!(
        matches!(
            code_detail(&rated),
            Some((ShareCode::TooLarge, Some(detail))) if detail.contains("write rate")
        ),
        "{rated:?}"
    );
    assert_eq!(std::fs::read(fix.root.join("note")).unwrap(), b"ab");

    fix.cfg.write_rate_bytes = phux_config::DEFAULT_SHARE_WRITE_RATE_BYTES;
    fix.cfg.max_share_bytes = 4;
    let quoted = fix.run(edit("note", b"ab", b"abcdef"));
    assert!(
        matches!(
            code_detail(&quoted),
            Some((ShareCode::TooLarge, Some(detail))) if detail.contains("share limit")
        ),
        "{quoted:?}"
    );
    assert_eq!(std::fs::read(fix.root.join("note")).unwrap(), b"ab");
}

#[test]
fn a_move_onto_an_excluded_name_is_refused() {
    let fix = Fix::new();
    let wrote = fix.run(ShareRequest::Write {
        path: "pub.txt".to_owned(),
        if_absent: false,
        idempotency_key: None,
        upload_id: None,
        offset: 0,
        data: b"public".to_vec(),
        end: true,
        base_rev: None,
    });
    assert!(
        matches!(wrote, ShareAnswer::Write { staged: false, .. }),
        "{wrote:?}"
    );
    let moved = fix.run(ShareRequest::Mv {
        from: "pub.txt".to_owned(),
        to: ".env".to_owned(),
        from_rev: None,
        to_rev: None,
    });
    assert_eq!(
        code_detail(&moved),
        Some((ShareCode::Forbidden, None)),
        "{moved:?}"
    );
    assert!(
        !fix.root.join(".env").exists(),
        "the excluded name was created"
    );
    assert_eq!(std::fs::read(fix.root.join("pub.txt")).unwrap(), b"public");
}

#[test]
fn an_excluded_digest_is_omitted_from_the_change_feed() {
    let fix = Fix::new();
    let database = fix.state.join("notes.db");
    let mut store = super::store::ShareStore::open(&fix.root, &database).unwrap();
    store.set_actor("feed");
    let wrote = store.perform(ShareRequest::Write {
        path: "keep".to_owned(),
        if_absent: false,
        idempotency_key: None,
        upload_id: None,
        offset: 0,
        data: b"visible".to_vec(),
        end: true,
        base_rev: None,
    });
    assert!(matches!(wrote, ShareAnswer::Write { .. }), "{wrote:?}");
    let secret = hex::encode(sha2::Sha256::digest(b"secret"));
    super::journal::append_change(
        &store.db,
        ".env",
        ShareChangeOp::Write,
        1,
        &secret,
        6,
        "feed",
    )
    .unwrap();
    let ShareAnswer::Changes { changes, .. } = store.poll_changes(0, 100).unwrap() else {
        panic!("feed");
    };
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
}

#[test]
fn an_edit_and_a_move_refuse_an_excluded_name() {
    let fix = Fix::new();
    std::fs::write(fix.root.join(".env"), b"secret").unwrap();
    let moved = fix.run(ShareRequest::Mv {
        from: ".env".to_owned(),
        to: "pub.txt".to_owned(),
        from_rev: None,
        to_rev: None,
    });
    assert_eq!(
        code_detail(&moved),
        Some((ShareCode::Forbidden, None)),
        "{moved:?}"
    );
    assert!(
        !fix.root.join("pub.txt").exists(),
        "mv published the excluded file"
    );
    assert_eq!(std::fs::read(fix.root.join(".env")).unwrap(), b"secret");

    let edited = fix.run(edit(".env", b"secret", b"nope"));
    assert_eq!(
        code_detail(&edited),
        Some((ShareCode::Forbidden, None)),
        "{edited:?}"
    );
    assert_eq!(std::fs::read(fix.root.join(".env")).unwrap(), b"secret");
}

#[test]
fn grep_uses_the_configured_exclude_list() {
    let mut fix = Fix::new();
    fix.cfg.excludes.push("Secret".to_owned());
    std::fs::create_dir(fix.root.join("secret")).unwrap();
    std::fs::write(fix.root.join("secret/note"), b"token\n").unwrap();
    std::fs::write(fix.root.join("keep.txt"), b"token\n").unwrap();
    let answer = fix.run(ShareRequest::Grep {
        prefix: String::new(),
        pattern: "token".to_owned(),
        fixed: true,
        context: 0,
        max_matches: 0,
        all: false,
    });
    let ShareAnswer::Grep { matches, .. } = answer else {
        panic!("{answer:?}");
    };
    let paths: Vec<_> = matches.iter().map(|hit| hit.path.as_str()).collect();
    assert_eq!(paths, ["keep.txt"], "{paths:?}");
}

#[test]
fn ls_omits_the_recorded_revision_of_an_excluded_name() {
    let mut fix = Fix::new();
    fix.cfg.excludes.push("Secret".to_owned());
    std::fs::write(fix.root.join(".env"), b"secret").unwrap();
    std::fs::write(fix.root.join("secret"), b"hidden").unwrap();
    std::fs::write(fix.root.join("keep.txt"), b"ok").unwrap();
    let database = fix.state.join("share").join("notes.db");
    let store = super::store::ShareStore::open(&fix.root, &database).unwrap();
    for (path, rev) in [(".env", 4_u64), ("secret", 9), ("keep.txt", 3)] {
        super::db::upsert_file(
            &store.db,
            &super::db::FileStamp {
                path,
                rev,
                sha256: "2bb80d537b1da3e38bd30361aa855686bde0eacd7162fef6a25fe97bf527a25b",
                size: 6,
                mtime: 0,
                mtime_ns: 0,
                ctime_ns: 0,
                ino: 1,
            },
        )
        .unwrap();
    }
    drop(store);
    let ShareAnswer::Ls { entries, .. } = fix.run(ShareRequest::Ls {
        prefix: String::new(),
    }) else {
        panic!("ls");
    };
    let rev_of = |name: &str| {
        entries
            .iter()
            .find(|entry| entry.name == name)
            .map(|entry| entry.rev)
    };
    assert_eq!(rev_of(".env"), Some(0), "{entries:?}");
    assert_eq!(rev_of("secret"), Some(0), "{entries:?}");
    assert_eq!(rev_of("keep.txt"), Some(3), "{entries:?}");
}

#[test]
fn an_excluded_directory_hides_its_descendants() {
    let mut fix = Fix::new();
    fix.cfg.excludes.push("secret".to_owned());
    std::fs::create_dir_all(fix.root.join("secret/a")).unwrap();
    std::fs::write(fix.root.join("secret/a/b"), b"hidden").unwrap();
    let database = fix.state.join("share").join("notes.db");
    let store = super::store::ShareStore::open(&fix.root, &database).unwrap();
    super::db::upsert_file(
        &store.db,
        &super::db::FileStamp {
            path: "secret/a/b",
            rev: 7,
            sha256: "2bb80d537b1da3e38bd30361aa855686bde0eacd7162fef6a25fe97bf527a25b",
            size: 6,
            mtime: 0,
            mtime_ns: 0,
            ctime_ns: 0,
            ino: 1,
        },
    )
    .unwrap();
    drop(store);
    for path in ["secret/a", "secret/a/b"] {
        let listed = fix.run(ShareRequest::Ls {
            prefix: path.to_owned(),
        });
        assert!(
            matches!(
                listed,
                ShareAnswer::Error {
                    code: ShareCode::Forbidden,
                    ..
                }
            ),
            "{path} ls {listed:?}"
        );
        let read = fix.run(ShareRequest::Read {
            path: path.to_owned(),
            offset: 0,
            max: 64,
        });
        assert!(
            matches!(
                read,
                ShareAnswer::Error {
                    code: ShareCode::Forbidden,
                    ..
                }
            ),
            "{path} read {read:?}"
        );
    }
}

#[test]
fn a_trailing_slash_exclude_forbids_the_folded_name() {
    let mut fix = Fix::new();
    let parsed = phux_config::parse_str(
        "[share]\nexcludes = [\"Secret/\"]\n",
        std::path::Path::new("config.toml"),
    )
    .expect("share config");
    fix.cfg.excludes = parsed.share.excludes;
    std::fs::create_dir_all(fix.root.join("secret/a")).unwrap();
    std::fs::write(fix.root.join("secret/a/b"), b"hidden").unwrap();
    let path = "secret/a/b";
    let read = fix.run(ShareRequest::Read {
        path: path.to_owned(),
        offset: 0,
        max: 64,
    });
    assert!(
        matches!(
            read,
            ShareAnswer::Error {
                code: ShareCode::Forbidden,
                ..
            }
        ),
        "{path} read {read:?}"
    );
    let listed = fix.run(ShareRequest::Ls {
        prefix: path.to_owned(),
    });
    assert!(
        matches!(
            listed,
            ShareAnswer::Error {
                code: ShareCode::Forbidden,
                ..
            }
        ),
        "{path} ls {listed:?}"
    );
}

#[test]
fn rm_of_an_excluded_file_does_not_return_its_digest() {
    let fix = Fix::new();
    std::fs::write(fix.root.join(".env"), b"secret").unwrap();
    let answer = fix.run(ShareRequest::Rm {
        path: ".env".to_owned(),
        base_rev: Some(9),
    });
    match answer {
        ShareAnswer::Error {
            code: ShareCode::Forbidden,
            current_rev: None,
            current_sha: None,
            ..
        } => {}
        other => panic!("excluded rm leaked the file: {other:?}"),
    }
    assert_eq!(std::fs::read(fix.root.join(".env")).unwrap(), b"secret");
}

#[test]
fn a_second_chunk_survives_while_another_command_holds_the_store() {
    let fix = Fix::new();
    let id = "4a8ca9499da140a8900219469c5f2fa1";
    let first = fix.run(chunk(id, 0, b"aa", false));
    assert!(
        matches!(
            first,
            ShareAnswer::Write {
                staged: true,
                size: 2,
                ..
            }
        ),
        "{first:?}"
    );
    let held = take_pooled(&fix.state, "notes").expect("the first chunk parked the store");
    let second = fix.run(chunk(id, 2, b"bb", true));
    assert!(
        matches!(
            second,
            ShareAnswer::Write {
                staged: false,
                size: 4,
                ..
            }
        ),
        "{second:?}"
    );
    assert_eq!(std::fs::read(fix.root.join("note")).unwrap(), b"aabb");
    drop(held);
}

#[tokio::test]
async fn a_live_changes_request_applies_an_exclude_added_after_open() {
    let fix = Fix::new();
    let secret = plant(&fix, "secret/note");
    let cancel = CancellationToken::new();
    let first = super::follow(
        &fix.cfg,
        &fix.state,
        "notes",
        changes(0, 0, 10),
        &cancel,
        (true, "feed", &[]),
    )
    .await;
    let first = feed_of(first);
    assert!(
        first.iter().any(|change| change.sha256 == secret),
        "the row is visible before the exclude is added: {first:?}"
    );
    let mut cfg = fix.cfg.clone();
    cfg.excludes.push("Secret".to_owned());
    let second = super::follow(
        &cfg,
        &fix.state,
        "notes",
        changes(0, 0, 10),
        &cancel,
        (true, "feed", &[]),
    )
    .await;
    let second = feed_of(second);
    assert!(
        second.iter().any(|change| change.path == "keep"),
        "{second:?}"
    );
    assert!(
        second
            .iter()
            .all(|change| change.path != "secret/note" && change.sha256 != secret),
        "{second:?}"
    );
}

#[tokio::test]
async fn an_excluded_row_does_not_hold_the_next_change() {
    let fix = Fix::new();
    let secret = plant(&fix, "secret/note");
    let mut cfg = fix.cfg.clone();
    cfg.excludes.push("Secret".to_owned());
    let started = tokio::time::Instant::now();
    let answer = super::follow(
        &cfg,
        &fix.state,
        "notes",
        changes(0, 3, 1),
        &CancellationToken::new(),
        (true, "feed", &[]),
    )
    .await;
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "the next change waited {:?}",
        started.elapsed()
    );
    let changes = feed_of(answer);
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(changes[0].path, "keep");
    assert_ne!(changes[0].sha256, secret);
}

fn plant(fix: &Fix, excluded: &str) -> String {
    let database = fix.state.join("share").join("notes.db");
    std::fs::create_dir_all(database.parent().unwrap()).unwrap();
    let mut store = super::store::ShareStore::open(&fix.root, &database).unwrap();
    store.set_actor("feed");
    let secret = hex::encode(sha2::Sha256::digest(b"secret"));
    super::journal::append_change(
        &store.db,
        excluded,
        ShareChangeOp::Write,
        1,
        &secret,
        6,
        "feed",
    )
    .unwrap();
    let wrote = store.perform(ShareRequest::Write {
        path: "keep".to_owned(),
        if_absent: false,
        idempotency_key: None,
        upload_id: None,
        offset: 0,
        data: b"visible".to_vec(),
        end: true,
        base_rev: None,
    });
    assert!(matches!(wrote, ShareAnswer::Write { .. }), "{wrote:?}");
    secret
}

fn changes(after: u64, wait_secs: u64, limit: u32) -> ShareRequest {
    ShareRequest::Changes {
        after,
        wait_secs,
        limit,
    }
}

fn feed_of(
    result: phux_protocol::wire::frame::CommandResult,
) -> Vec<phux_protocol::share::ShareChange> {
    match result {
        phux_protocol::wire::frame::CommandResult::OkWith(
            phux_protocol::wire::frame::CommandValue::Json(text),
        ) => match serde_json::from_str(&text).unwrap() {
            ShareAnswer::Changes { changes, .. } => changes,
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

fn edit(path: &str, old: &[u8], new: &[u8]) -> ShareRequest {
    ShareRequest::Edit {
        path: path.to_owned(),
        old: old.to_vec(),
        new: new.to_vec(),
        base_rev: None,
    }
}

fn chunk(id: &str, offset: u64, data: &[u8], end: bool) -> ShareRequest {
    ShareRequest::Write {
        path: "note".to_owned(),
        if_absent: false,
        idempotency_key: None,
        upload_id: Some(id.to_owned()),
        offset,
        data: data.to_vec(),
        end,
        base_rev: None,
    }
}
