use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use tokio::sync::{Notify, mpsc};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::Supervisor;
use crate::plugin_startup::rotate::CHECK_INTERVAL;

struct ClearDefer;
impl Drop for ClearDefer {
    fn drop(&mut self) {
        crate::plugin_startup::spawn::DEFER_REAP_PID.store(0, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Real-time bound. Tokio time is paused in the caller, so this yields
/// instead of sleeping on the runtime clock.
async fn until_real(limit: std::time::Duration, mut pred: impl FnMut() -> bool) -> bool {
    let deadline = std::time::Instant::now() + limit;
    loop {
        if pred() {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        tokio::task::yield_now().await;
    }
}

/// An idle supervisor with no catalog whose files live under `dir`.
fn supervisor(root: &CancellationToken, dir: &std::path::Path) -> Supervisor {
    Supervisor {
        root: root.clone(),
        socket: dir.join("phux.sock"),
        state_dir: dir.join("state"),
        profile: dir.join("state"),
        run_log: dir.join("plugin-runs.jsonl"),
        reload: None,
        catalog: super::StartupCatalog::default(),
        observation: None,
        hooks: None,
        report_at: Instant::now(),
        retired: Vec::new(),
        slots: Vec::new(),
        paused: false,
        logged_skips: BTreeSet::new(),
        origin: Instant::now(),
        rotate_at: Instant::now() + CHECK_INTERVAL,
        blocked: false,
        notify: Arc::new(Notify::new()),
    }
}

#[test]
fn empty_catalog_arms_no_timer() {
    crate::test_support::block_on_local(async {
        tokio::time::pause();
        let root = CancellationToken::new();
        let (_tx, mut rx) = mpsc::unbounded_channel();
        let supervisor = supervisor(&root, std::path::Path::new("/tmp"));
        assert_eq!(supervisor.next_deadline(), None);
        let task = tokio::task::spawn_local(async move {
            let mut supervisor = supervisor;
            supervisor.serve(&mut rx).await;
        });
        tokio::time::advance(std::time::Duration::from_secs(2)).await;
        tokio::task::yield_now().await;
        assert!(!task.is_finished(), "the supervisor stays parked");
        root.cancel();
        task.await.unwrap();
    });
}
