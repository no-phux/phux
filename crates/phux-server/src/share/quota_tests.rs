//! Concurrent staged writes share one quota reservation.

use std::sync::atomic::{AtomicU64, Ordering};

use phux_protocol::share::{ShareAnswer, ShareCode, ShareRequest};
use phux_protocol::wire::frame::CommandResult;

use super::{arm_stage_quota_gate, clear_stage_quota_gate, handle};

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

fn answer(result: CommandResult) -> ShareAnswer {
    match result {
        CommandResult::OkWith(phux_protocol::wire::frame::CommandValue::Json(text)) => {
            serde_json::from_str(&text).unwrap()
        }
        other => panic!("{other:?}"),
    }
}
