//! Concurrent staged writes share one quota reservation.

use std::sync::{Mutex, MutexGuard};

use phux_protocol::share::{ShareAnswer, ShareCode, ShareRequest};

use super::test_fix::{Fix, answer, chunk, write};
use super::{
    arm_stage_cap_gate, arm_stage_quota_gate, clear_stage_cap_gate, clear_stage_quota_gate, handle,
};

static GATE: Mutex<()> = Mutex::new(());

/// Serialises the tests that arm the process-wide stage gates. Each gate
/// parks only the arming fixture's actor, so other share tests run by.
fn serialised() -> MutexGuard<'static, ()> {
    GATE.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A share fixture with a ten-byte share quota.
fn small_share() -> Fix {
    let mut fix = Fix::new();
    fix.cfg.max_share_bytes = 10;
    fix
}

struct ClearGate;

impl Drop for ClearGate {
    fn drop(&mut self) {
        clear_stage_quota_gate();
    }
}

struct ClearCap;

impl Drop for ClearCap {
    fn drop(&mut self) {
        clear_stage_cap_gate();
    }
}

/// Runs `requests` as the fixture's actor on concurrent threads.
fn race(fix: &Fix, requests: [ShareRequest; 2]) -> Vec<ShareAnswer> {
    let mut threads = Vec::new();
    for request in requests {
        let cfg = fix.cfg.clone();
        let state = fix.state.clone();
        let cred = fix.cred.clone();
        threads.push(std::thread::spawn(move || {
            handle(&cfg, &state, "notes", request, &cred)
        }));
    }
    threads
        .into_iter()
        .map(|thread| answer(thread.join().unwrap()))
        .collect()
}

fn count(answers: &[ShareAnswer], matches: impl Fn(&ShareAnswer) -> bool) -> usize {
    answers.iter().filter(|answer| matches(answer)).count()
}

fn over_the_share_limit(answer: &ShareAnswer) -> bool {
    matches!(
        answer,
        ShareAnswer::Error {
            code: ShareCode::TooLarge,
            detail: Some(detail),
            ..
        } if detail.contains("share limit")
    )
}

#[test]
fn two_stages_cannot_overshoot_the_quota() {
    let _one = serialised();
    let _clear = ClearGate;
    let fix = small_share();
    arm_stage_quota_gate(&fix.cred, 2);
    let answers = race(
        &fix,
        [
            chunk("a", Some(&"a".repeat(32)), 0, b"123456", false),
            chunk("b", Some(&"b".repeat(32)), 0, b"123456", false),
        ],
    );
    let staged = count(&answers, |answer| {
        matches!(
            answer,
            ShareAnswer::Write {
                staged: true,
                size: 6,
                ..
            }
        )
    });
    assert_eq!(staged, 1, "{answers:?}");
    assert_eq!(count(&answers, over_the_share_limit), 1, "{answers:?}");
}

#[test]
fn two_first_chunks_cannot_both_take_the_last_stage_slot() {
    let _one = serialised();
    let _clear = ClearCap;
    let fix = Fix::new();
    let first_chunk = |index: usize| {
        chunk(
            &format!("p{index}"),
            Some(&format!("{index:032x}")),
            0,
            b"x",
            false,
        )
    };
    for index in 0..7 {
        let staged = fix.run(first_chunk(index));
        assert!(
            matches!(staged, ShareAnswer::Write { staged: true, .. }),
            "{staged:?}"
        );
    }
    arm_stage_cap_gate(&fix.cred, 2);
    let answers = race(&fix, [first_chunk(7), first_chunk(8)]);
    let staged = count(&answers, |item| {
        matches!(item, ShareAnswer::Write { staged: true, .. })
    });
    let refused = count(&answers, |item| {
        matches!(
            item,
            ShareAnswer::Error {
                code: ShareCode::Forbidden,
                ..
            }
        )
    });
    assert_eq!(staged, 1, "{answers:?}");
    assert_eq!(refused, 1, "{answers:?}");
}

#[test]
fn two_extends_recheck_the_file_limit_under_the_lock() {
    let _one = serialised();
    let _clear = ClearGate;
    let mut fix = Fix::new();
    fix.cfg.max_file_bytes = 10;
    let id = Some("cccccccccccccccccccccccccccccccc");
    let started = fix.run(chunk("note", id, 0, b"1234", false));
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
    arm_stage_quota_gate(&fix.cred, 2);
    let extend = || chunk("note", id, 4, b"123456", false);
    let answers = race(&fix, [extend(), extend()]);
    let extended = count(&answers, |item| {
        matches!(
            item,
            ShareAnswer::Write {
                staged: true,
                size: 10,
                ..
            }
        )
    });
    let refused = count(&answers, |item| matches!(item, ShareAnswer::Error { .. }));
    assert_eq!(extended, 1, "{answers:?}");
    assert_eq!(refused, 1, "{answers:?}");
}

#[test]
fn two_oneshot_writes_cannot_overshoot_the_quota() {
    let _one = serialised();
    let _clear = ClearGate;
    let fix = small_share();
    arm_stage_quota_gate(&fix.cred, 2);
    let answers = race(&fix, [write("a", b"123456"), write("b", b"123456")]);
    let wrote = count(&answers, |item| {
        matches!(
            item,
            ShareAnswer::Write {
                staged: false,
                size: 6,
                ..
            }
        )
    });
    assert_eq!(wrote, 1, "{answers:?}");
    assert_eq!(count(&answers, over_the_share_limit), 1, "{answers:?}");
}

/// `cargo test` runs every share test in one process: a gate armed for one
/// fixture must not park another fixture's writers.
#[test]
fn an_armed_gate_parks_only_its_own_actor() {
    let _one = serialised();
    let _clear = ClearGate;
    let _cap = ClearCap;
    let armed = Fix::new();
    arm_stage_quota_gate(&armed.cred, 2);
    arm_stage_cap_gate(&armed.cred, 2);
    let other = Fix::new();
    let (sent, done) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let staged = other.run(chunk("x", Some(&"d".repeat(32)), 0, b"1", false));
        let _ = sent.send(staged);
    });
    let Ok(staged) = done.recv_timeout(std::time::Duration::from_secs(10)) else {
        panic!("another fixture's write parked on this test's gate");
    };
    assert!(
        matches!(staged, ShareAnswer::Write { staged: true, .. }),
        "{staged:?}"
    );
}
