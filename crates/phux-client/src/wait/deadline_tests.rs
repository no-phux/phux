//! A stalled peer ends the wait at the deadline, not never.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use phux_protocol::ResourceId;
use tokio::net::UnixListener;
use tokio::time::Instant;

use phux_core::screen::{SCHEMA_VERSION, ScreenState};

use super::{
    Condition, DEFAULT_POLL_INTERVAL, FIRST_READ_FLOOR, MatchScope, WaitOutcome, WaitResult,
    poll_until_scoped_with_deadline,
};
use crate::deadline::Deadline;
use crate::testkit::{self, ScriptSpec, ScriptedServer};

const BUDGET: Duration = Duration::from_millis(300);
/// Slack for a loaded machine; a regression overruns by far more.
const TOLERANCE: Duration = Duration::from_secs(3);
/// A regression fails here instead of hanging the test run.
const WEDGE: Duration = Duration::from_secs(10);

async fn wait_for(socket: &Path, budget: Duration, needle: &str) -> (WaitResult, Duration) {
    let condition = Condition::Contains(needle.to_owned());
    let scope = MatchScope::default();
    let start = Instant::now();
    let poll = poll_until_scoped_with_deadline(
        socket,
        ResourceId::local(1),
        &condition,
        Deadline::new(Some(budget)),
        DEFAULT_POLL_INTERVAL,
        &scope,
    );
    let result = tokio::time::timeout(WEDGE, poll)
        .await
        .expect("the wait must return; a timeout here is the wedge itself")
        .expect("a stalled peer is a timeout, not an error");
    (result, start.elapsed())
}

fn assert_timed_out_on_time(result: &WaitResult, elapsed: Duration) {
    assert!(matches!(result.outcome, WaitOutcome::TimedOut));
    assert_eq!(result.polls, 0, "no read ever completed");
    // A stall costs the later of the budget and the first-read floor.
    let min = BUDGET.max(FIRST_READ_FLOOR);
    assert!(elapsed >= min, "gave up early after {elapsed:?}");
    assert!(elapsed < min + TOLERANCE, "overran: {elapsed:?}");
}

fn showing(text: &str) -> ScreenState {
    ScreenState {
        schema_version: SCHEMA_VERSION,
        pane: 1,
        cols: 80,
        rows: 1,
        lines: vec![text.to_owned()],
        ..ScreenState::default()
    }
}

#[tokio::test]
async fn a_peer_that_never_answers_hello_ends_the_wait_on_time() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (socket, peer) = testkit::spawn_hold_silent(dir.path());

    let (result, elapsed) = wait_for(&socket, BUDGET, "never printed").await;
    assert_timed_out_on_time(&result, elapsed);
    peer.abort();
}

#[tokio::test]
async fn a_peer_that_never_answers_get_screen_ends_the_wait_on_time() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (socket, peer) =
        testkit::spawn_serve_every(dir.path(), || ScriptSpec::new().wedge_screen_reads());

    let (result, elapsed) = wait_for(&socket, BUDGET, "never printed").await;
    assert_timed_out_on_time(&result, elapsed);
    peer.abort();
}

/// A zero budget checks exactly once: met if the screen matches, else a
/// prompt timeout.
#[tokio::test]
async fn a_zero_budget_checks_once() {
    for (text, outcome) in [
        ("READY", WaitOutcome::Met),
        ("still building", WaitOutcome::TimedOut),
    ] {
        let dir = tempfile::tempdir().expect("tempdir");
        let screen = showing(text);
        let (socket, peer) =
            testkit::spawn_serve_every(dir.path(), move || ScriptSpec::new().screen(&screen));

        let (result, elapsed) = wait_for(&socket, Duration::ZERO, "READY").await;
        assert_eq!(result.outcome, outcome, "{text}");
        assert_eq!(result.polls, 1, "{text}");
        assert_eq!(result.screen.lines, vec![text.to_owned()]);
        assert!(
            elapsed < TOLERANCE,
            "no polling past the one read: {elapsed:?}"
        );
        peer.abort();
    }
}

/// Each wait needs several reads to satisfy `Idle`, yet opens exactly one
/// connection, however many agents poll at once.
#[tokio::test]
async fn each_wait_polls_over_one_persistent_connection() {
    for agents in [1, 8, 32] {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join(format!("poll-{agents}.sock"));
        let listener = UnixListener::bind(&socket).expect("bind");
        let accepted = Arc::new(AtomicUsize::new(0));
        let server_count = Arc::clone(&accepted);
        let ready = showing("steady");
        let peer = tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.expect("accept polling client");
                server_count.fetch_add(1, Ordering::Relaxed);
                let spec = ScriptSpec::new().screen(&ready);
                tokio::spawn(ScriptedServer::on_stream(stream, spec).run());
            }
        });

        let mut waits = Vec::with_capacity(agents);
        for _ in 0..agents {
            let socket = socket.clone();
            waits.push(tokio::spawn(async move {
                poll_until_scoped_with_deadline(
                    &socket,
                    ResourceId::local(1),
                    &Condition::Idle(Duration::ZERO),
                    Deadline::new(Some(Duration::from_secs(2))),
                    Duration::from_millis(1),
                    &MatchScope::default(),
                )
                .await
                .expect("poll wait")
            }));
        }
        for wait in waits {
            let result = wait.await.expect("poll task");
            assert!(matches!(result.outcome, WaitOutcome::Met));
            assert!(result.polls >= 2, "idle requires repeated reads");
        }
        assert_eq!(accepted.load(Ordering::Relaxed), agents);
        peer.abort();
    }
}
