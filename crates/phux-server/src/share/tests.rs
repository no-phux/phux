mod uploads;

use super::*;
use phux_protocol::share::{ShareChangeOp, ShareRequest};
use phux_protocol::wire::frame::{CommandResult, ErrorCode};

fn entry(name: &str, path: &std::path::Path) -> phux_config::ShareEntry {
    phux_config::ShareEntry {
        name: name.to_owned(),
        path: path.display().to_string(),
        joined: phux_config::JoinedAccess::default(),
        exclude: Vec::new(),
    }
}

// Darwin puts its default temp directory under /private, which is not a
// permitted configured share root. The test roots must sit outside that tree.
fn share_test_dir() -> std::path::PathBuf {
    if cfg!(target_os = "macos") {
        std::env::home_dir().expect("home for share test fixture")
    } else {
        std::env::temp_dir()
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
    let cfg = phux_config::ShareCfg {
        enabled,
        entries: entries.to_vec(),
        ..phux_config::ShareCfg::default()
    };
    super::handle(&cfg, state_dir, name, request, actor)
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
fn a_write_then_a_staged_chunk_keeps_the_old_bytes() {
    let dir = share_test_dir().join(format!(
        "phux-share-store-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let root = dir.join("notes");
    let state = dir.join("state");
    std::fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let entries = [entry("notes", &root)];
    let write = |data: &[u8], end: bool| {
        handle(
            true,
            &entries,
            &state,
            "notes",
            ShareRequest::Write {
                path: "note".to_owned(),
                if_absent: false,
                idempotency_key: None,
                upload_id: (!end).then(|| "4a8ca9499da140a8900219469c5f2fa1".to_owned()),
                offset: 0,
                data: data.to_vec(),
                end,
            },
            "",
        )
    };
    assert!(matches!(write(b"old", true), CommandResult::OkWith(_)));
    assert_eq!(std::fs::read(root.join("note")).unwrap(), b"old");
    assert!(matches!(write(b"new", false), CommandResult::OkWith(_)));
    assert_eq!(
        std::fs::read(root.join("note")).unwrap(),
        b"old",
        "a chunk that is not the end must not replace the file"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn fixture(
    label: &str,
) -> (
    std::path::PathBuf,
    std::path::PathBuf,
    Vec<phux_config::ShareEntry>,
) {
    let dir = share_test_dir().join(format!(
        "phux-share-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos())
    ));
    let root = dir.join("notes");
    let state = dir.join("state");
    std::fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let entries = vec![entry("notes", &root)];
    (dir, state, entries)
}

fn changes_req(after: u64, wait_secs: u64, limit: u32) -> ShareRequest {
    ShareRequest::Changes {
        after,
        wait_secs,
        limit,
    }
}

fn write_req(path: &str, data: &[u8]) -> ShareRequest {
    ShareRequest::Write {
        path: path.to_owned(),
        if_absent: false,
        idempotency_key: None,
        upload_id: None,
        offset: 0,
        data: data.to_vec(),
        end: true,
    }
}

fn feed(result: CommandResult) -> ShareAnswer {
    match result {
        CommandResult::OkWith(CommandValue::Json(text)) => serde_json::from_str(&text).unwrap(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_publish_a_replacement_and_a_removal_are_ordered() {
    let (dir, state, entries) = fixture("ops");
    assert!(matches!(
        feed(handle(
            true,
            &entries,
            &state,
            "notes",
            write_req("note", b"one"),
            "owner"
        )),
        ShareAnswer::Write { rev: 1, .. }
    ));
    assert!(matches!(
        feed(handle(
            true,
            &entries,
            &state,
            "notes",
            write_req("note", b"two"),
            "owner"
        )),
        ShareAnswer::Write { rev: 2, .. }
    ));
    let removed = feed(handle(
        true,
        &entries,
        &state,
        "notes",
        ShareRequest::Rm {
            path: "note".to_owned(),
        },
        "owner",
    ));
    assert!(matches!(removed, ShareAnswer::Removed { .. }));
    let listed = feed(handle(
        true,
        &entries,
        &state,
        "notes",
        ShareRequest::Changes {
            after: 0,
            wait_secs: 0,
            limit: 10,
        },
        "owner",
    ));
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
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn changes_for_a_share_the_caller_cannot_name_are_empty() {
    let (dir, state, _) = fixture("denied");
    let missing = feed(handle(
        true,
        &[],
        &state,
        "notes",
        ShareRequest::Changes {
            after: 0,
            wait_secs: 30,
            limit: 100,
        },
        "other-credential",
    ));
    assert_eq!(
        missing,
        ShareAnswer::Error {
            code: ShareCode::NotFound,
            detail: None,
        }
    );
    let off = watch_sync_unavailable();
    assert!(matches!(
        off,
        CommandResult::Error {
            code: ErrorCode::Unavailable,
            ..
        }
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

fn watch_sync_unavailable() -> CommandResult {
    handle(
        false,
        &[],
        std::path::Path::new("/tmp"),
        "notes",
        ShareRequest::Changes {
            after: 0,
            wait_secs: 60,
            limit: 1000,
        },
        "other-credential",
    )
}

#[tokio::test]
async fn the_long_poll_wakes_on_a_write_within_100ms() {
    let _gate = timing_gate().await;
    let (dir, state, entries) = fixture("wake");
    let cancel = CancellationToken::new();
    let watching = {
        let state = state.clone();
        let entries = entries.clone();
        let cancel = cancel.clone();
        tokio::spawn(async move {
            watch(
                true,
                &entries,
                &state,
                "notes",
                changes_req(0, 30, 10),
                &cancel,
                super::journal::FeedLens::owner(),
            )
            .await
        })
    };
    tokio::time::sleep(Duration::from_millis(40)).await;
    let wrote = handle(
        true,
        &entries,
        &state,
        "notes",
        write_req("note", b"hi"),
        "writer",
    );
    assert!(matches!(wrote, CommandResult::OkWith(_)));
    let joined = tokio::time::timeout(Duration::from_millis(100), watching)
        .await
        .expect("the wait noticed the write within 100ms");
    let ShareAnswer::Changes { changes, .. } = feed(joined.expect("watch")) else {
        panic!("changes");
    };
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, "note");
    assert_eq!(changes[0].op, ShareChangeOp::Create);
    assert_eq!(changes[0].actor_credential, "writer");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn the_deadline_returns_an_empty_feed() {
    let (dir, state, entries) = fixture("deadline");
    let started = tokio::time::Instant::now();
    let result = watch(
        true,
        &entries,
        &state,
        "notes",
        changes_req(0, 1, 10),
        &CancellationToken::new(),
        super::journal::FeedLens::owner(),
    )
    .await;
    assert!(started.elapsed() >= Duration::from_millis(800));
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(
        feed(result),
        ShareAnswer::Changes {
            changes: Vec::new(),
            cursor: 0,
        }
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn cancelling_the_caller_abandons_the_wait() {
    let (dir, state, entries) = fixture("abandon");
    let cancel = CancellationToken::new();
    let watching = {
        let state = state.clone();
        let entries = entries.clone();
        let cancel = cancel.clone();
        tokio::spawn(async move {
            watch(
                true,
                &entries,
                &state,
                "notes",
                changes_req(0, 60, 10),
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
        feed(joined.expect("watch")),
        ShareAnswer::Changes {
            changes: Vec::new(),
            cursor: 0,
        }
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ordering_is_monotonic_under_concurrent_writers() {
    let (dir, state, entries) = fixture("order");
    let mut threads = Vec::new();
    for worker in 0..4 {
        let entries = entries.clone();
        let state = state.clone();
        threads.push(std::thread::spawn(move || {
            let mut seqs = Vec::new();
            for n in 0..5 {
                let answer = feed(handle(
                    true,
                    &entries,
                    &state,
                    "notes",
                    write_req(&format!("w{worker}-{n}"), b"x"),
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
    let listed = feed(handle(
        true,
        &entries,
        &state,
        "notes",
        ShareRequest::Changes {
            after: 0,
            wait_secs: 0,
            limit: 100,
        },
        "",
    ));
    let ShareAnswer::Changes { changes, .. } = listed else {
        panic!("{listed:?}");
    };
    let seqs: Vec<_> = changes.iter().map(|change| change.seq).collect();
    assert_eq!(seqs, (1..=20).collect::<Vec<_>>());
    assert!(changes.iter().all(|change| change.path.starts_with('w')));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_hub_with_no_entries_exposes_nothing_and_writes_nothing() {
    let dir = std::env::temp_dir().join(format!(
        "phux-share-empty-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let state = dir.join("state");
    let ls = handle(
        true,
        &[],
        &state,
        "notes",
        ShareRequest::Ls {
            prefix: String::new(),
        },
        "",
    );
    let CommandResult::OkWith(phux_protocol::wire::frame::CommandValue::Json(text)) = ls else {
        panic!("{ls:?}");
    };
    let answer: phux_protocol::share::ShareAnswer = serde_json::from_str(&text).unwrap();
    assert!(matches!(
        answer,
        phux_protocol::share::ShareAnswer::Ls { entries, .. } if entries.is_empty()
    ));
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
            upload_id: None,
            offset: 0,
            data: b"x".to_vec(),
            end: true,
        },
        ShareRequest::Rm {
            path: "note".to_owned(),
        },
        ShareRequest::Changes {
            after: 0,
            wait_secs: 30,
            limit: 10,
        },
    ] {
        let result = handle(true, &[], &state, "notes", request, "");
        let CommandResult::OkWith(phux_protocol::wire::frame::CommandValue::Json(text)) = result
        else {
            panic!("{result:?}");
        };
        assert!(text.contains("not_found"), "{text}");
    }
    assert!(
        !state.join("share").exists(),
        "an empty hub must not create a store directory or a database"
    );
    let _ = std::fs::remove_dir_all(&dir);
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
    let (dir, state, entries) = fixture("opens");
    let database = state.join("share").join("notes.db");
    let cancel = CancellationToken::new();
    let database_probe = database.clone();
    let probe = tokio::spawn(async move {
        let mut peak = 0usize;
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(25)).await;
            peak = peak.max(store::live_for(&database_probe));
            if peak >= 2 {
                break;
            }
        }
        peak
    });
    let one = watch(
        true,
        &entries,
        &state,
        "notes",
        changes_req(0, 2, 10),
        &cancel,
        journal::FeedLens::owner(),
    );
    let two = watch(
        true,
        &entries,
        &state,
        "notes",
        changes_req(0, 2, 10),
        &cancel,
        journal::FeedLens::owner(),
    );
    let _ = tokio::join!(one, two);
    let peak = probe.await.unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(peak >= 2, "two waits held {peak} store; they shared one");
}

#[test]
fn a_feed_open_leaves_the_runtime_free() {
    let _gate = timing_gate_blocking();
    let _clear = StopBlockingOpen;
    let (dir, state, entries) = fixture("open-stall");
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
            true,
            &entries,
            &state,
            "notes",
            changes_req(0, 0, 10),
            &CancellationToken::new(),
            journal::FeedLens::owner(),
        )
        .await;
        flag.load(std::sync::atomic::Ordering::Relaxed)
    });
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        progressed,
        "opening the share store ran on the runtime thread"
    );
}

#[test]
fn a_feed_read_leaves_the_runtime_free() {
    let _gate = timing_gate_blocking();
    let _clear = StopBlockingRead;
    let (dir, state, entries) = fixture("stall");
    journal::BLOCK_READ.store(true, std::sync::atomic::Ordering::Relaxed);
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
            true,
            &entries,
            &state,
            "notes",
            changes_req(0, 0, 10),
            &CancellationToken::new(),
            journal::FeedLens::owner(),
        )
        .await;
        flag.load(std::sync::atomic::Ordering::Relaxed)
    });
    let _ = std::fs::remove_dir_all(&dir);
    assert!(progressed);
}

#[test]
fn parallel_publishes_of_one_path_get_distinct_revisions() {
    let (dir, state, entries) = fixture("race");
    let n = 8usize;
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(n));
    let mut threads = Vec::new();
    for i in 0..n {
        let barrier = barrier.clone();
        let state = state.clone();
        let entries = entries.clone();
        threads.push(std::thread::spawn(move || {
            barrier.wait();
            let payload = [u8::try_from(i).unwrap_or(0); 32];
            let answer = feed(handle(
                true,
                &entries,
                &state,
                "notes",
                write_req("note", &payload),
                "race",
            ));
            match answer {
                ShareAnswer::Write { rev, .. } => rev,
                other => panic!("{other:?}"),
            }
        }));
    }
    let mut revs: Vec<_> = threads
        .into_iter()
        .map(|thread| thread.join().unwrap())
        .collect();
    revs.sort_unstable();
    assert_eq!(revs, (1..=n as u64).collect::<Vec<_>>());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn owner_connections_hold_the_twenty_first_removal() {
    assert_eq!(credential_key(None, 1), credential_key(None, 21));
    assert_eq!(credential_key(Some(""), 3), "owner");
    assert_eq!(credential_key(Some("sha256:abc"), 9), "sha256:abc");
    let key = format!("rail-{}", std::process::id());
    let rm = phux_protocol::wire::frame::Command::Share {
        name: "notes".to_owned(),
        request: ShareRequest::Rm {
            path: "note".to_owned(),
        },
    };
    for _ in 0..20 {
        assert!(!hold_share_rm(&rm, &key, 20, 10));
        record_share_rm(&key, 10);
    }
    assert!(hold_share_rm(&rm, &key, 20, 10));
}
