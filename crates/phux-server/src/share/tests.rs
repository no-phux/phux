mod cancel;
mod cas;
mod grep;
mod paths;
mod perf;
mod uploads;

use super::test_fix::{Fix, answer, changes, write};
use super::*;
use crate::test_support::share_test_dir;
use phux_protocol::share::{ShareChangeOp, ShareRequest};
use phux_protocol::wire::frame::{CommandResult, ErrorCode};

fn cfg_of(enabled: bool, entries: &[phux_config::ShareEntry]) -> phux_config::ShareCfg {
    phux_config::ShareCfg {
        enabled,
        entries: entries.to_vec(),
        ..phux_config::ShareCfg::default()
    }
}

fn entry(name: &str, path: &std::path::Path) -> phux_config::ShareEntry {
    phux_config::ShareEntry {
        name: name.to_owned(),
        path: path.display().to_string(),
        joined: phux_config::JoinedAccess::default(),
        exclude: Vec::new(),
    }
}

fn handle(
    enabled: bool,
    entries: &[phux_config::ShareEntry],
    state_dir: &std::path::Path,
    name: &str,
    request: ShareRequest,
    actor: &str,
) -> CommandResult {
    super::handle(&cfg_of(enabled, entries), state_dir, name, request, actor)
}

#[test]
fn disabled_share_is_unavailable() {
    let result = handle(
        false,
        &[],
        std::path::Path::new("/tmp"),
        "notes",
        ShareRequest::Ls {
            prefix: String::new(),
        },
        "",
    );
    match result {
        CommandResult::Error { code, .. } => assert_eq!(code, ErrorCode::Unavailable),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_publish_a_replacement_and_a_removal_are_ordered() {
    let fix = Fix::new();
    assert!(matches!(
        fix.run(write("note", b"one")),
        ShareAnswer::Write { rev: 1, .. }
    ));
    assert!(matches!(
        fix.run(write("note", b"two")),
        ShareAnswer::Write { rev: 2, .. }
    ));
    let removed = fix.run(ShareRequest::Rm {
        path: "note".to_owned(),
        base_rev: None,
    });
    assert!(matches!(removed, ShareAnswer::Removed { .. }));
    let listed = fix.run(changes(0, 0, 10));
    let ShareAnswer::Changes { changes, .. } = listed else {
        panic!("{listed:?}");
    };
    let ops: Vec<_> = changes.iter().map(|change| change.op).collect();
    assert_eq!(
        ops,
        vec![
            ShareChangeOp::Create,
            ShareChangeOp::Write,
            ShareChangeOp::Rm
        ]
    );
    assert!(changes.iter().all(|change| change.path == "note"));
    assert!(changes.windows(2).all(|pair| pair[0].seq < pair[1].seq));
}

#[test]
fn changes_for_a_share_the_caller_cannot_name_are_empty() {
    let fix = Fix::new();
    let missing = answer(handle(
        true,
        &[],
        &fix.state,
        "notes",
        changes(0, 30, 100),
        "other-credential",
    ));
    assert_eq!(
        missing,
        ShareAnswer::Error {
            code: ShareCode::NotFound,
            detail: None,
            current_rev: None,
            current_sha: None,
        }
    );
    let off = handle(
        false,
        &[],
        std::path::Path::new("/tmp"),
        "notes",
        changes(0, 60, 1000),
        "other-credential",
    );
    assert!(matches!(
        off,
        CommandResult::Error {
            code: ErrorCode::Unavailable,
            ..
        }
    ));
}

#[tokio::test]
async fn the_long_poll_wakes_on_a_write_within_100ms() {
    let _gate = timing_gate().await;
    let fix = Fix::new();
    let cancel = CancellationToken::new();
    let watching = {
        let cfg = fix.cfg.clone();
        let state = fix.state.clone();
        let cancel = cancel.clone();
        tokio::spawn(async move {
            watch(
                &cfg,
                &state,
                "notes",
                changes(0, 30, 10),
                &cancel,
                super::journal::FeedLens::owner(),
            )
            .await
        })
    };
    tokio::time::sleep(Duration::from_millis(40)).await;
    fix.run_as("writer", write("note", b"hi"));
    let joined = tokio::time::timeout(Duration::from_millis(100), watching)
        .await
        .expect("the wait noticed the write within 100ms");
    let ShareAnswer::Changes { changes, .. } = answer(joined.expect("watch")) else {
        panic!("changes");
    };
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, "note");
    assert_eq!(changes[0].op, ShareChangeOp::Create);
    assert_eq!(changes[0].actor_credential, "writer");
}

#[tokio::test]
async fn the_deadline_returns_an_empty_feed() {
    let fix = Fix::new();
    let started = tokio::time::Instant::now();
    let result = watch(
        &fix.cfg,
        &fix.state,
        "notes",
        changes(0, 1, 10),
        &CancellationToken::new(),
        super::journal::FeedLens::owner(),
    )
    .await;
    assert!(started.elapsed() >= Duration::from_millis(800));
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(
        answer(result),
        ShareAnswer::Changes {
            changes: Vec::new(),
            cursor: 0,
        }
    );
}

#[tokio::test]
async fn cancelling_the_caller_abandons_the_wait() {
    let fix = Fix::new();
    let cancel = CancellationToken::new();
    let watching = {
        let cfg = fix.cfg.clone();
        let state = fix.state.clone();
        let cancel = cancel.clone();
        tokio::spawn(async move {
            watch(
                &cfg,
                &state,
                "notes",
                changes(0, 60, 10),
                &cancel,
                super::journal::FeedLens::owner(),
            )
            .await
        })
    };
    tokio::time::sleep(Duration::from_millis(40)).await;
    let started = std::time::Instant::now();
    cancel.cancel();
    let joined = tokio::time::timeout(Duration::from_millis(200), watching)
        .await
        .expect("the wait ended when the caller dropped it");
    assert!(started.elapsed() < Duration::from_millis(200));
    assert_eq!(
        answer(joined.expect("watch")),
        ShareAnswer::Changes {
            changes: Vec::new(),
            cursor: 0,
        }
    );
}

#[test]
fn ordering_is_monotonic_under_concurrent_writers() {
    let fix = Fix::new();
    let mut threads = Vec::new();
    for worker in 0..4 {
        let cfg = fix.cfg.clone();
        let state = fix.state.clone();
        threads.push(std::thread::spawn(move || {
            let mut seqs = Vec::new();
            for n in 0..5 {
                let answer = answer(super::handle(
                    &cfg,
                    &state,
                    "notes",
                    write(&format!("w{worker}-{n}"), b"x"),
                    &format!("c{worker}"),
                ));
                let ShareAnswer::Write { seq, .. } = answer else {
                    panic!("{answer:?}");
                };
                seqs.push(seq);
            }
            seqs
        }));
    }
    let mut all = Vec::new();
    for thread in threads {
        let seqs = thread.join().expect("writer");
        let mut previous = 0;
        for seq in &seqs {
            assert!(*seq > previous, "one writer's sequences go backwards");
            previous = *seq;
        }
        all.extend(seqs);
    }
    all.sort_unstable();
    assert_eq!(all, (1..=20).collect::<Vec<_>>());
    let listed = fix.run_as("", changes(0, 0, 100));
    let ShareAnswer::Changes { changes, .. } = listed else {
        panic!("{listed:?}");
    };
    let seqs: Vec<_> = changes.iter().map(|change| change.seq).collect();
    assert_eq!(seqs, (1..=20).collect::<Vec<_>>());
    assert!(changes.iter().all(|change| change.path.starts_with('w')));
}

fn timing_semaphore() -> &'static std::sync::Arc<tokio::sync::Semaphore> {
    static GATE: std::sync::LazyLock<std::sync::Arc<tokio::sync::Semaphore>> =
        std::sync::LazyLock::new(|| std::sync::Arc::new(tokio::sync::Semaphore::new(1)));
    &GATE
}

async fn timing_gate() -> tokio::sync::OwnedSemaphorePermit {
    timing_semaphore().clone().acquire_owned().await.unwrap()
}

fn timing_gate_blocking() -> tokio::sync::OwnedSemaphorePermit {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime
        .block_on(timing_semaphore().clone().acquire_owned())
        .unwrap()
}

struct StopBlockingRead;

impl Drop for StopBlockingRead {
    fn drop(&mut self) {
        journal::BLOCK_READ.store(false, std::sync::atomic::Ordering::Relaxed);
    }
}

struct StopBlockingOpen;

impl Drop for StopBlockingOpen {
    fn drop(&mut self) {
        store::BLOCK_OPEN.store(false, std::sync::atomic::Ordering::Relaxed);
    }
}

#[test]
fn a_connection_holds_at_most_four_feed_waits() {
    let client = crate::state::ClientId(90_001);
    let other = crate::state::ClientId(90_002);
    let first = try_feed_permit(client).expect("a connection may hold four waits");
    let second = try_feed_permit(client).expect("a connection may hold four waits");
    let third = try_feed_permit(client).expect("a connection may hold four waits");
    let fourth = try_feed_permit(client).expect("a connection may hold four waits");
    assert!(try_feed_permit(client).is_none());
    let extra = try_feed_permit(other).expect("another connection has its own cap");
    drop(extra);
    drop(fourth);
    assert!(try_feed_permit(client).is_some());
    drop((first, second, third));
}

#[tokio::test]
async fn each_waiter_opens_its_own_store() {
    let fix = Fix::new();
    let database = fix.state.join("share").join("notes.db");
    let cancel = CancellationToken::new();
    // Sample for as long as the waits last, not a fixed second: a slow
    // second open on a loaded runner can land after that. Two live stores
    // end both waits early.
    let probe = async {
        let mut peak = 0usize;
        for _ in 0..1200 {
            tokio::time::sleep(Duration::from_millis(25)).await;
            peak = peak.max(store::live_for(&database));
            if peak >= 2 {
                break;
            }
        }
        cancel.cancel();
        peak
    };
    let one = watch(
        &fix.cfg,
        &fix.state,
        "notes",
        changes(0, 30, 10),
        &cancel,
        journal::FeedLens::owner(),
    );
    let two = watch(
        &fix.cfg,
        &fix.state,
        "notes",
        changes(0, 30, 10),
        &cancel,
        journal::FeedLens::owner(),
    );
    let (_, _, peak) = tokio::join!(one, two, probe);
    assert!(peak >= 2, "two waits held {peak} store; they shared one");
}

#[test]
fn a_feed_open_leaves_the_runtime_free() {
    let _gate = timing_gate_blocking();
    let _clear = StopBlockingOpen;
    let fix = Fix::new();
    store::BLOCK_OPEN.store(true, std::sync::atomic::Ordering::Relaxed);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let local = tokio::task::LocalSet::new();
    let progressed = local.block_on(&runtime, async {
        let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag2 = std::sync::Arc::clone(&flag);
        tokio::task::spawn_local(async move {
            flag2.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        let _ = watch(
            &fix.cfg,
            &fix.state,
            "notes",
            changes(0, 0, 10),
            &CancellationToken::new(),
            journal::FeedLens::owner(),
        )
        .await;
        flag.load(std::sync::atomic::Ordering::Relaxed)
    });
    assert!(
        progressed,
        "opening the share store ran on the runtime thread"
    );
}

#[test]
fn a_feed_read_leaves_the_runtime_free() {
    let _gate = timing_gate_blocking();
    let _clear = StopBlockingRead;
    let fix = Fix::new();
    journal::BLOCK_READ.store(true, std::sync::atomic::Ordering::Relaxed);
    journal::READ_STARTED.store(false, std::sync::atomic::Ordering::Relaxed);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let local = tokio::task::LocalSet::new();
    let progressed = local.block_on(&runtime, async {
        let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag2 = std::sync::Arc::clone(&flag);
        // The open may await on a blocking thread before the read. This task
        // only records progress once that read has started, so a poll_changes
        // that then blocks this thread leaves the flag unset.
        tokio::task::spawn_local(async move {
            while !journal::READ_STARTED.load(std::sync::atomic::Ordering::Relaxed) {
                tokio::task::yield_now().await;
            }
            flag2.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        let _ = watch(
            &fix.cfg,
            &fix.state,
            "notes",
            changes(0, 0, 10),
            &CancellationToken::new(),
            journal::FeedLens::owner(),
        )
        .await;
        flag.load(std::sync::atomic::Ordering::Relaxed)
    });
    assert!(
        progressed,
        "reading the share feed ran on the runtime thread"
    );
}

#[path = "rail_tests.rs"]
mod rail_tests;
