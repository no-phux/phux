//! Concurrent staged writes share one quota reservation.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use phux_protocol::share::{ShareAnswer, ShareCode, ShareRequest};
use phux_protocol::wire::frame::CommandResult;

use super::{
    arm_stage_cap_gate, arm_stage_quota_gate, clear_stage_cap_gate, clear_stage_quota_gate, handle,
};

static GATE: Mutex<()> = Mutex::new(());

static N: AtomicU64 = AtomicU64::new(0);

struct Fix {
    root: std::path::PathBuf,
    state: std::path::PathBuf,
    cfg: phux_config::ShareCfg,
}

impl Fix {
    fn new() -> Self {
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("phux-share-quota-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("notes");
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let mut cfg = phux_config::ShareCfg {
            enabled: true,
            entries: vec![phux_config::ShareEntry {
                name: "notes".to_owned(),
                path: root.display().to_string(),
                joined: phux_config::JoinedAccess::Rw,
                exclude: Vec::new(),
            }],
            ..phux_config::ShareCfg::default()
        };
        cfg.max_share_bytes = 10;
        Self {
            state: dir.join("state"),
            root,
            cfg,
        }
    }
}

struct ClearGate;

impl Drop for ClearGate {
    fn drop(&mut self) {
        clear_stage_quota_gate();
    }
}

#[test]
fn two_stages_cannot_overshoot_the_quota() {
    let _one = GATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _clear = ClearGate;
    let fix = Fix::new();
    arm_stage_quota_gate(2);
    let mut threads = Vec::new();
    for (path, id) in [
        ("a", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
        ("b", "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"),
    ] {
        let cfg = fix.cfg.clone();
        let state = fix.state.clone();
        threads.push(std::thread::spawn(move || {
            handle(&cfg, &state, "notes", chunk(path, id), "quota")
        }));
    }
    let answers: Vec<_> = threads
        .into_iter()
        .map(|thread| thread.join().unwrap())
        .map(answer)
        .collect();
    let staged = answers
        .iter()
        .filter(|answer| {
            matches!(
                answer,
                ShareAnswer::Write {
                    staged: true,
                    size: 6,
                    ..
                }
            )
        })
        .count();
    let refused = answers
        .iter()
        .filter(|answer| {
            matches!(
                answer,
                ShareAnswer::Error {
                    code: ShareCode::TooLarge,
                    detail: Some(detail),
                    ..
                } if detail.contains("share limit")
            )
        })
        .count();
    assert_eq!(staged, 1, "{answers:?}");
    assert_eq!(refused, 1, "{answers:?}");
    let _ = std::fs::remove_dir_all(fix.root.parent().unwrap());
}

#[test]
fn two_first_chunks_cannot_both_take_the_last_stage_slot() {
    let _one = GATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _clear = ClearCap;
    let mut fix = Fix::new();
    fix.cfg.max_share_bytes = phux_config::DEFAULT_SHARE_BYTES;
    for index in 0..7 {
        let staged = answer(handle(
            &fix.cfg,
            &fix.state,
            "notes",
            staged_chunk(&format!("p{index}"), &format!("{index:032x}"), 0, b"x"),
            "cap",
        ));
        assert!(
            matches!(staged, ShareAnswer::Write { staged: true, .. }),
            "{staged:?}"
        );
    }
    arm_stage_cap_gate(2);
    let mut threads = Vec::new();
    for index in 7..9 {
        let cfg = fix.cfg.clone();
        let state = fix.state.clone();
        threads.push(std::thread::spawn(move || {
            handle(
                &cfg,
                &state,
                "notes",
                staged_chunk(&format!("p{index}"), &format!("{index:032x}"), 0, b"x"),
                "cap",
            )
        }));
    }
    let answers: Vec<_> = threads
        .into_iter()
        .map(|thread| answer(thread.join().unwrap()))
        .collect();
    let staged = answers
        .iter()
        .filter(|item| matches!(item, ShareAnswer::Write { staged: true, .. }))
        .count();
    let refused = answers
        .iter()
        .filter(|item| {
            matches!(
                item,
                ShareAnswer::Error {
                    code: ShareCode::Forbidden,
                    ..
                }
            )
        })
        .count();
    assert_eq!(staged, 1, "{answers:?}");
    assert_eq!(refused, 1, "{answers:?}");
}

#[test]
fn two_extends_recheck_the_file_limit_under_the_lock() {
    let _one = GATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _clear = ClearGate;
    let mut fix = Fix::new();
    fix.cfg.max_share_bytes = phux_config::DEFAULT_SHARE_BYTES;
    fix.cfg.max_file_bytes = 10;
    let id = "cccccccccccccccccccccccccccccccc";
    let started = answer(handle(
        &fix.cfg,
        &fix.state,
        "notes",
        staged_chunk("note", id, 0, b"1234"),
        "limit",
    ));
    assert!(
        matches!(
            started,
            ShareAnswer::Write {
                staged: true,
                size: 4,
                ..
            }
        ),
        "{started:?}"
    );
    arm_stage_quota_gate(2);
    let mut threads = Vec::new();
    for _ in 0..2 {
        let cfg = fix.cfg.clone();
        let state = fix.state.clone();
        threads.push(std::thread::spawn(move || {
            handle(
                &cfg,
                &state,
                "notes",
                staged_chunk("note", id, 4, b"123456"),
                "limit",
            )
        }));
    }
    let answers: Vec<_> = threads
        .into_iter()
        .map(|thread| answer(thread.join().unwrap()))
        .collect();
    let extended = answers
        .iter()
        .filter(|item| {
            matches!(
                item,
                ShareAnswer::Write {
                    staged: true,
                    size: 10,
                    ..
                }
            )
        })
        .count();
    let refused = answers
        .iter()
        .filter(|item| matches!(item, ShareAnswer::Error { .. }))
        .count();
    assert_eq!(extended, 1, "{answers:?}");
    assert_eq!(refused, 1, "{answers:?}");
}

#[test]
fn two_oneshot_writes_cannot_overshoot_the_quota() {
    let _one = GATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _clear = ClearGate;
    let fix = Fix::new();
    arm_stage_quota_gate(2);
    let mut threads = Vec::new();
    for path in ["a", "b"] {
        let cfg = fix.cfg.clone();
        let state = fix.state.clone();
        let path = path.to_owned();
        threads.push(std::thread::spawn(move || {
            handle(&cfg, &state, "notes", oneshot(&path), "shot")
        }));
    }
    let answers: Vec<_> = threads
        .into_iter()
        .map(|thread| answer(thread.join().unwrap()))
        .collect();
    let wrote = answers
        .iter()
        .filter(|item| {
            matches!(
                item,
                ShareAnswer::Write {
                    staged: false,
                    size: 6,
                    ..
                }
            )
        })
        .count();
    let refused = answers
        .iter()
        .filter(|item| {
            matches!(
                item,
                ShareAnswer::Error {
                    code: ShareCode::TooLarge,
                    detail: Some(detail),
                    ..
                } if detail.contains("share limit")
            )
        })
        .count();
    assert_eq!(wrote, 1, "{answers:?}");
    assert_eq!(refused, 1, "{answers:?}");
}

struct ClearCap;

impl Drop for ClearCap {
    fn drop(&mut self) {
        clear_stage_cap_gate();
    }
}

fn chunk(path: &str, id: &str) -> ShareRequest {
    ShareRequest::Write {
        path: path.to_owned(),
        if_absent: false,
        idempotency_key: None,
        upload_id: Some(id.to_owned()),
        offset: 0,
        data: b"123456".to_vec(),
        end: false,
        base_rev: None,
    }
}

fn staged_chunk(path: &str, id: &str, offset: u64, data: &[u8]) -> ShareRequest {
    ShareRequest::Write {
        path: path.to_owned(),
        if_absent: false,
        idempotency_key: None,
        upload_id: Some(id.to_owned()),
        offset,
        data: data.to_vec(),
        end: false,
        base_rev: None,
    }
}

fn oneshot(path: &str) -> ShareRequest {
    ShareRequest::Write {
        path: path.to_owned(),
        if_absent: false,
        idempotency_key: None,
        upload_id: None,
        offset: 0,
        data: b"123456".to_vec(),
        end: true,
        base_rev: None,
    }
}

fn answer(result: CommandResult) -> ShareAnswer {
    match result {
        CommandResult::OkWith(phux_protocol::wire::frame::CommandValue::Json(text)) => {
            serde_json::from_str(&text).unwrap()
        }
        other => panic!("{other:?}"),
    }
}
