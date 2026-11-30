//! Compare-and-swap, idempotency, edit, external changes, grep, and path escapes.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::{Arc, Barrier};
use std::thread;

use phux_protocol::share::{ShareAnswer, ShareCode, ShareRequest};
use phux_protocol::wire::frame::{CommandResult, CommandValue, ErrorCode};
use sha2::{Digest, Sha256};

use super::{ShareHub, handle, store::ShareStore};

fn scratch() -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "phux-share-cas-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos())
    ));
    let _ = fs::remove_dir_all(&dir);
    let root = dir.join("notes");
    fs::create_dir_all(&root).unwrap();
    (dir, root)
}

struct Fixture {
    dir: PathBuf,
    root: PathBuf,
    store: ShareStore,
}

impl Fixture {
    fn new() -> Self {
        let (dir, root) = scratch();
        let db = dir.join("state").join("notes.db");
        let store = ShareStore::open(&root, &db).unwrap();
        Self { dir, root, store }
    }

    fn run(&self, credential: &str, request: ShareRequest) -> ShareAnswer {
        self.store.perform("notes", credential, request)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn write_req(path: &str, data: &[u8], base_rev: Option<u64>, key: Option<&str>) -> ShareRequest {
    ShareRequest::Write {
        path: path.to_owned(),
        if_absent: false,
        idempotency_key: key.map(str::to_owned),
        offset: 0,
        data: data.to_vec(),
        end: true,
        base_rev,
    }
}

fn sha(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn entry(name: &str, path: &std::path::Path) -> phux_config::ShareEntry {
    phux_config::ShareEntry {
        name: name.to_owned(),
        path: path.display().to_string(),
    }
}

#[test]
fn disabled_share_is_unavailable() {
    let result = handle(
        &ShareHub::default(),
        false,
        &[],
        std::path::Path::new("/tmp"),
        "notes",
        "owner",
        ShareRequest::Ls {
            prefix: String::new(),
        },
    );
    match result {
        CommandResult::Error { code, .. } => assert_eq!(code, ErrorCode::Unavailable),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_write_then_a_staged_chunk_keeps_the_old_bytes() {
    let (dir, root) = scratch();
    let root = root.canonicalize().unwrap();
    let state = dir.join("state");
    let entries = [entry("notes", &root)];
    let hub = ShareHub::default();
    let write = |data: &[u8], end: bool| {
        handle(
            &hub,
            true,
            &entries,
            &state,
            "notes",
            "owner",
            ShareRequest::Write {
                path: "note".to_owned(),
                if_absent: false,
                idempotency_key: None,
                offset: 0,
                data: data.to_vec(),
                end,
                base_rev: None,
            },
        )
    };
    assert!(matches!(write(b"old", true), CommandResult::OkWith(_)));
    assert_eq!(fs::read(root.join("note")).unwrap(), b"old");
    assert!(matches!(write(b"new", false), CommandResult::OkWith(_)));
    assert_eq!(fs::read(root.join("note")).unwrap(), b"old");
    assert_eq!(hub.opens(), 1);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn streamed_chunks_publish_one_revision() {
    let fix = Fixture::new();
    let staged = fix.run(
        "owner",
        ShareRequest::Write {
            path: "note".to_owned(),
            if_absent: false,
            idempotency_key: None,
            offset: 0,
            data: b"hello".to_vec(),
            end: false,
            base_rev: None,
        },
    );
    assert!(matches!(
        staged,
        ShareAnswer::Write {
            staged: true,
            size: 5,
            ..
        }
    ));
    assert!(!fix.root.join("note").exists());
    let published = fix.run(
        "owner",
        ShareRequest::Write {
            path: "note".to_owned(),
            if_absent: false,
            idempotency_key: None,
            offset: 5,
            data: b"!".to_vec(),
            end: true,
            base_rev: Some(0),
        },
    );
    match published {
        ShareAnswer::Write {
            rev: 1,
            staged: false,
            sha256,
            size: 6,
            ..
        } => assert_eq!(sha256, sha(b"hello!")),
        other => panic!("{other:?}"),
    }
    assert_eq!(fs::read(fix.root.join("note")).unwrap(), b"hello!");
}

#[test]
fn one_of_two_writers_on_the_same_base_wins() {
    let fix = Arc::new(Fixture::new());
    let start = Arc::new(Barrier::new(2));
    let mut threads = Vec::new();
    for (mark, body) in [(b'a', &b"alpha"[..]), (b'b', &b"beta"[..])] {
        let fix = Arc::clone(&fix);
        let start = Arc::clone(&start);
        threads.push(thread::spawn(move || {
            start.wait();
            let _ = mark;
            fix.run("owner", write_req("note", body, Some(0), None))
        }));
    }
    let answers: Vec<_> = threads
        .into_iter()
        .map(|thread| thread.join().unwrap())
        .collect();
    let wins = answers
        .iter()
        .filter(|answer| {
            matches!(
                answer,
                ShareAnswer::Write {
                    rev: 1,
                    staged: false,
                    ..
                }
            )
        })
        .count();
    let stale = answers
        .iter()
        .filter(|answer| {
            matches!(
                answer,
                ShareAnswer::Error {
                    code: ShareCode::StaleRevision,
                    current_rev: Some(1),
                    ..
                }
            )
        })
        .count();
    assert_eq!(wins, 1, "{answers:?}");
    assert_eq!(stale, 1, "{answers:?}");
    let bytes = fs::read(fix.root.join("note")).unwrap();
    assert!(bytes == b"alpha" || bytes == b"beta", "{bytes:?}");
}

#[test]
fn a_second_writer_on_the_same_base_is_stale() {
    let fix = Fixture::new();
    assert!(matches!(
        fix.run("owner", write_req("note", b"one", Some(0), None)),
        ShareAnswer::Write { rev: 1, .. }
    ));
    match fix.run("owner", write_req("note", b"two", Some(0), None)) {
        ShareAnswer::Error {
            code: ShareCode::StaleRevision,
            current_rev: Some(1),
            current_sha: Some(sha256),
        } => assert_eq!(sha256, sha(b"one")),
        other => panic!("{other:?}"),
    }
    assert_eq!(fs::read(fix.root.join("note")).unwrap(), b"one");
}

#[test]
fn the_same_key_returns_the_first_write_and_a_different_request_is_refused() {
    let fix = Fixture::new();
    let first = fix.run("owner", write_req("note", b"one", Some(0), Some("k")));
    let ShareAnswer::Write { rev: 1, seq, .. } = first.clone() else {
        panic!("{first:?}");
    };
    let again = fix.run("owner", write_req("note", b"one", Some(0), Some("k")));
    assert_eq!(again, first);
    assert_eq!(fs::read(fix.root.join("note")).unwrap(), b"one");
    match fix.run("owner", write_req("note", b"two", Some(1), Some("k"))) {
        ShareAnswer::Error {
            code: ShareCode::Conflict,
            ..
        } => {}
        other => panic!("{other:?}"),
    }
    assert_eq!(fs::read(fix.root.join("note")).unwrap(), b"one");
    let other = fix.run("device", write_req("note", b"three", Some(1), Some("k")));
    assert!(
        matches!(other, ShareAnswer::Write { rev: 2, .. }),
        "{other:?}"
    );
    assert!(
        seq < match other {
            ShareAnswer::Write { seq, .. } => seq,
            _ => 0,
        }
    );
}

#[test]
fn edit_refuses_zero_or_two_matches_and_applies_one() {
    let fix = Fixture::new();
    fix.run("owner", write_req("note", b"hello world hello", None, None));
    let refused = fix.run(
        "owner",
        ShareRequest::Edit {
            path: "note".to_owned(),
            old: b"hello".to_vec(),
            new: b"hey".to_vec(),
            base_rev: Some(1),
        },
    );
    assert!(matches!(
        refused,
        ShareAnswer::Error {
            code: ShareCode::Forbidden,
            ..
        }
    ));
    assert_eq!(
        fs::read(fix.root.join("note")).unwrap(),
        b"hello world hello"
    );
    let missing = fix.run(
        "owner",
        ShareRequest::Edit {
            path: "note".to_owned(),
            old: b"absent".to_vec(),
            new: b"x".to_vec(),
            base_rev: None,
        },
    );
    assert!(matches!(
        missing,
        ShareAnswer::Error {
            code: ShareCode::Forbidden,
            ..
        }
    ));
    fix.run("owner", write_req("note", b"hello world", Some(1), None));
    let edited = fix.run(
        "owner",
        ShareRequest::Edit {
            path: "note".to_owned(),
            old: b"hello".to_vec(),
            new: b"goodbye".to_vec(),
            base_rev: Some(2),
        },
    );
    match edited {
        ShareAnswer::Edited { rev: 3, .. } => {}
        other => panic!("{other:?}"),
    }
    assert_eq!(fs::read(fix.root.join("note")).unwrap(), b"goodbye world");
}

#[test]
fn an_external_append_bumps_the_revision() {
    let fix = Fixture::new();
    fix.run("owner", write_req("note", b"hello\n", None, None));
    let mut file = fs::OpenOptions::new()
        .append(true)
        .open(fix.root.join("note"))
        .unwrap();
    std::io::Write::write_all(&mut file, b"more\n").unwrap();
    drop(file);
    match fix.run(
        "owner",
        ShareRequest::Read {
            path: "note".to_owned(),
            offset: 0,
            max: 64,
        },
    ) {
        ShareAnswer::Read { rev: 2, data, .. } => assert_eq!(data, b"hello\nmore\n"),
        other => panic!("{other:?}"),
    }
    match fix.run("owner", write_req("note", b"nope", Some(1), None)) {
        ShareAnswer::Error {
            code: ShareCode::StaleRevision,
            current_rev: Some(2),
            ..
        } => {}
        other => panic!("{other:?}"),
    }
    assert_eq!(fs::read(fix.root.join("note")).unwrap(), b"hello\nmore\n");
}

#[test]
fn rm_and_mv_are_conditional_on_every_path() {
    let fix = Fixture::new();
    fix.run("owner", write_req("a", b"alpha", Some(0), None));
    fix.run("owner", write_req("b", b"beta", Some(0), None));
    let stale = fix.run(
        "owner",
        ShareRequest::Rm {
            path: "a".to_owned(),
            base_rev: Some(0),
        },
    );
    assert!(matches!(
        stale,
        ShareAnswer::Error {
            code: ShareCode::StaleRevision,
            ..
        }
    ));
    assert_eq!(fs::read(fix.root.join("a")).unwrap(), b"alpha");
    let removed = fix.run(
        "owner",
        ShareRequest::Rm {
            path: "a".to_owned(),
            base_rev: Some(1),
        },
    );
    assert!(matches!(removed, ShareAnswer::Removed { .. }));
    assert!(!fix.root.join("a").exists());

    fix.run("owner", write_req("a", b"alpha", Some(0), None));
    let blocked = fix.run(
        "owner",
        ShareRequest::Mv {
            from: "a".to_owned(),
            to: "b".to_owned(),
            from_rev: Some(1),
            to_rev: Some(0),
        },
    );
    assert!(matches!(
        blocked,
        ShareAnswer::Error {
            code: ShareCode::StaleRevision,
            ..
        }
    ));
    assert_eq!(fs::read(fix.root.join("a")).unwrap(), b"alpha");
    assert_eq!(fs::read(fix.root.join("b")).unwrap(), b"beta");
    let moved = fix.run(
        "owner",
        ShareRequest::Mv {
            from: "a".to_owned(),
            to: "c".to_owned(),
            from_rev: Some(1),
            to_rev: Some(0),
        },
    );
    assert!(
        matches!(moved, ShareAnswer::Moved { rev: 2, .. }),
        "{moved:?}"
    );
    assert!(!fix.root.join("a").exists());
    assert_eq!(fs::read(fix.root.join("c")).unwrap(), b"alpha");
}

fn grep(
    fix: &Fixture,
    prefix: &str,
    pattern: &str,
    fixed: bool,
    context: u32,
    max_matches: u32,
    all: bool,
) -> ShareAnswer {
    fix.run(
        "owner",
        ShareRequest::Grep {
            prefix: prefix.to_owned(),
            pattern: pattern.to_owned(),
            fixed,
            context,
            max_matches,
            all,
        },
    )
}

#[test]
fn grep_caps_and_skips_the_default_names() {
    let fix = Fixture::new();
    fs::create_dir_all(fix.root.join("src")).unwrap();
    fs::write(fix.root.join("src/a.txt"), b"keep alpha\nkeep beta\n").unwrap();
    fs::create_dir_all(fix.root.join("node_modules/pkg")).unwrap();
    fs::write(fix.root.join("node_modules/pkg/a.txt"), b"keep hidden\n").unwrap();
    fs::create_dir_all(fix.root.join(".git")).unwrap();
    fs::write(fix.root.join(".git/config"), b"keep git\n").unwrap();
    fs::create_dir_all(fix.root.join("target")).unwrap();
    fs::write(fix.root.join("target/out"), b"keep target\n").unwrap();
    fs::create_dir_all(fix.root.join(".venv")).unwrap();
    fs::write(fix.root.join(".venv/py"), b"keep venv\n").unwrap();
    fs::write(fix.root.join(".env"), b"keep secret\n").unwrap();
    let big = fix.root.join("src/big.bin");
    let mut bytes = vec![b'x'; (8 * 1024 * 1024) + 8];
    bytes.extend(b"\nkeep huge\n");
    fs::write(&big, bytes).unwrap();

    match grep(&fix, "", "keep", true, 0, 0, false) {
        ShareAnswer::Grep { matches, truncated } => {
            assert!(!truncated, "{matches:?}");
            let paths: Vec<_> = matches.iter().map(|hit| hit.path.as_str()).collect();
            assert_eq!(paths, ["src/a.txt", "src/a.txt"], "{paths:?}");
        }
        other => panic!("{other:?}"),
    }

    match grep(&fix, "src", "keep", true, 0, 1, false) {
        ShareAnswer::Grep {
            matches,
            truncated: true,
        } => assert_eq!(matches.len(), 1),
        other => panic!("{other:?}"),
    }

    let wide = "keep ".to_owned() + &"y".repeat(2000);
    fs::write(
        fix.root.join("src/wide.txt"),
        format!("{wide}\n").repeat(800),
    )
    .unwrap();
    match grep(&fix, "src/wide.txt", "keep", true, 0, 10_000, false) {
        ShareAnswer::Grep {
            matches,
            truncated: true,
        } => {
            let bytes: usize = matches
                .iter()
                .map(|hit| hit.path.len() + hit.text.len())
                .sum();
            assert!(bytes <= 1024 * 1024, "{bytes}");
            assert!(!matches.is_empty());
        }
        other => panic!("{other:?}"),
    }

    match grep(&fix, "", "keep huge", true, 0, 0, false) {
        ShareAnswer::Grep { matches, .. } => assert!(matches.is_empty(), "{matches:?}"),
        other => panic!("{other:?}"),
    }
    match grep(&fix, "src/big.bin", "keep huge", true, 0, 0, true) {
        ShareAnswer::Grep { matches, truncated } => {
            assert!(!truncated);
            assert_eq!(matches.len(), 1, "{matches:?}");
            assert_eq!(matches[0].text, "keep huge");
        }
        other => panic!("{other:?}"),
    }

    let bad = grep(&fix, "", "(", false, 0, 0, false);
    assert!(matches!(
        bad,
        ShareAnswer::Error {
            code: ShareCode::InvalidPattern,
            ..
        }
    ));

    match grep(&fix, "src/a.txt", "beta", true, 1, 0, false) {
        ShareAnswer::Grep { matches, .. } => {
            assert_eq!(matches.len(), 1, "{matches:?}");
            assert_eq!(matches[0].line, 2);
            assert_eq!(matches[0].text, "keep alpha\nkeep beta");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn paths_that_leave_the_share_are_refused() {
    let fix = Fixture::new();
    let outside = fix.dir.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret"), b"secret").unwrap();
    symlink(&outside, fix.root.join("link")).unwrap();
    fs::create_dir(fix.root.join("real")).unwrap();
    symlink(outside.join("secret"), fix.root.join("real/link")).unwrap();
    fix.run("owner", write_req("note", b"safe", Some(0), None));

    let bad = [
        "../outside/secret",
        "/etc/passwd",
        "a/../../outside/secret",
        "a//b",
        "a/./b",
        ".git/config",
        ".GIT/config",
        "git~1/config",
        ".phux-share/x",
        ".PHUX-SHARE/x",
        "dir/.phux-tmp-1",
        "link/secret",
        "real/link",
    ];
    for path in bad {
        for request in [
            write_req(path, b"nope", None, None),
            ShareRequest::Edit {
                path: path.to_owned(),
                old: b"a".to_vec(),
                new: b"b".to_vec(),
                base_rev: None,
            },
            ShareRequest::Rm {
                path: path.to_owned(),
                base_rev: None,
            },
            ShareRequest::Mv {
                from: path.to_owned(),
                to: "dest".to_owned(),
                from_rev: None,
                to_rev: None,
            },
            ShareRequest::Mv {
                from: "note".to_owned(),
                to: path.to_owned(),
                from_rev: None,
                to_rev: None,
            },
            ShareRequest::Grep {
                prefix: path.to_owned(),
                pattern: "x".to_owned(),
                fixed: true,
                context: 0,
                max_matches: 0,
                all: false,
            },
        ] {
            let answer = fix.run("owner", request);
            assert!(
                matches!(
                    answer,
                    ShareAnswer::Error {
                        code: ShareCode::InvalidPath | ShareCode::Forbidden | ShareCode::NotFound,
                        ..
                    }
                ),
                "{path}: {answer:?}"
            );
        }
    }
    assert_eq!(fs::read(outside.join("secret")).unwrap(), b"secret");
    assert!(!outside.join("nope").exists());
    assert_eq!(fs::read(fix.root.join("note")).unwrap(), b"safe");
}

#[test]
fn a_hub_with_no_entries_exposes_nothing_and_writes_nothing() {
    let dir = std::env::temp_dir().join(format!(
        "phux-share-empty-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos())
    ));
    fs::create_dir_all(&dir).unwrap();
    let state = dir.join("state");
    let hub = ShareHub::default();
    let ls = handle(
        &hub,
        true,
        &[],
        &state,
        "notes",
        "owner",
        ShareRequest::Ls {
            prefix: String::new(),
        },
    );
    let CommandResult::OkWith(CommandValue::Json(text)) = ls else {
        panic!("{ls:?}");
    };
    let answer: ShareAnswer = serde_json::from_str(&text).unwrap();
    assert!(matches!(answer, ShareAnswer::Ls { entries, .. } if entries.is_empty()));
    for request in [
        ShareRequest::Read {
            path: "note".to_owned(),
            offset: 0,
            max: 1,
        },
        ShareRequest::Write {
            path: "note".to_owned(),
            if_absent: false,
            idempotency_key: None,
            offset: 0,
            data: b"x".to_vec(),
            end: true,
            base_rev: None,
        },
        ShareRequest::Edit {
            path: "note".to_owned(),
            old: b"a".to_vec(),
            new: b"b".to_vec(),
            base_rev: None,
        },
        ShareRequest::Rm {
            path: "note".to_owned(),
            base_rev: None,
        },
        ShareRequest::Mv {
            from: "note".to_owned(),
            to: "other".to_owned(),
            from_rev: None,
            to_rev: None,
        },
        ShareRequest::Grep {
            prefix: String::new(),
            pattern: "x".to_owned(),
            fixed: true,
            context: 0,
            max_matches: 0,
            all: false,
        },
    ] {
        let result = handle(&hub, true, &[], &state, "notes", "owner", request);
        let CommandResult::OkWith(CommandValue::Json(text)) = result else {
            panic!("{result:?}");
        };
        assert!(text.contains("not_found"), "{text}");
    }
    assert!(
        !state.join("share").exists(),
        "an empty hub must not create a store directory or a database"
    );
    assert_eq!(hub.opens(), 0);
    let _ = fs::remove_dir_all(&dir);
}
