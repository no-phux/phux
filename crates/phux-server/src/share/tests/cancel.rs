//! Cancel while the first feed open is blocked on the blocking pool.

use std::sync::atomic::Ordering;
use std::time::Duration;

use phux_protocol::share::ShareAnswer;
use tokio_util::sync::CancellationToken;

use super::{Fix, answer, changes, timing_gate};

struct StopBlockingRead;

impl Drop for StopBlockingRead {
    fn drop(&mut self) {
        super::super::journal::BLOCK_READ.store(false, Ordering::Relaxed);
    }
}

#[tokio::test]
async fn cancel_during_the_blocked_read_returns_within_budget() {
    let _gate = timing_gate().await;
    let _clear = StopBlockingRead;
    let fix = Fix::new();
    super::super::journal::BLOCK_READ.store(true, Ordering::Relaxed);
    super::super::journal::READ_STARTED.store(false, Ordering::Relaxed);
    let cancel = CancellationToken::new();
    let watching = {
        let cfg = fix.cfg.clone();
        let state = fix.state.clone();
        let cancel = cancel.clone();
        tokio::spawn(async move {
            super::super::watch(
                &cfg,
                &state,
                "notes",
                changes(0, 60, 10),
                &cancel,
                super::super::journal::FeedLens::owner(),
            )
            .await
        })
    };
    let started_read = tokio::time::timeout(Duration::from_secs(2), async {
        while !super::super::journal::READ_STARTED.load(Ordering::Relaxed) {
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(
        started_read.is_ok(),
        "the first feed open did not reach the blocked read"
    );
    let started = std::time::Instant::now();
    cancel.cancel();
    let joined = tokio::time::timeout(Duration::from_millis(200), watching)
        .await
        .expect("the blocked open returned when the caller cancelled");
    assert!(started.elapsed() < Duration::from_millis(200));
    assert_eq!(
        answer(joined.expect("watch")),
        ShareAnswer::Changes {
            changes: Vec::new(),
            cursor: 0,
        }
    );
}
