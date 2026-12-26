use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use tokio::sync::{Notify, mpsc};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::Supervisor;
use crate::plugin_startup::STOP_GRACE;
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
        plugin_state: dir.join("state"),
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
fn failed_reload_keeps_running_process() {
    crate::test_support::block_on_local(async {
        let tmp = tempfile::tempdir().unwrap();
        let root = CancellationToken::new();
        let mut supervisor = supervisor(&root, tmp.path());
        supervisor.start_fresh(crate::plugin_startup::StartupSpec {
            plugin_id: "plug".into(),
            plugin_name: "Plug".into(),
            plugin_version: "0.1.0".into(),
            startup_id: "web".into(),
            command: vec!["/bin/sleep".into(), "30".into()],
            plugin_root: tmp.path().to_path_buf(),
            manifest_hash: 1,
        });
        let pid = supervisor.slots[0].child.as_ref().unwrap().pid();
        supervisor.reload = Some(super::PluginStartupSource::new(|| {
            Err("bad manifest".into())
        }));
        supervisor.reload().await;
        assert_eq!(supervisor.slots[0].child.as_ref().unwrap().pid(), pid);
        supervisor.stop_all(STOP_GRACE).await;
    });
}

#[test]
fn replacement_with_identical_manifest_in_new_root_retires_old_process() {
    crate::test_support::block_on_local(async {
        let tmp = tempfile::tempdir().unwrap();
        let first = tmp.path().join("first");
        let second = tmp.path().join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        let root = CancellationToken::new();
        let mut supervisor = supervisor(&root, tmp.path());
        let spec = crate::plugin_startup::StartupSpec {
            plugin_id: "plug".into(),
            plugin_name: "Plug".into(),
            plugin_version: "0.1.0".into(),
            startup_id: "web".into(),
            command: vec!["/bin/sleep".into(), "30".into()],
            plugin_root: first,
            manifest_hash: 1,
        };
        let catalog = |spec| super::StartupCatalog {
            admitted: vec![spec],
            ..super::StartupCatalog::default()
        };
        supervisor.apply(catalog(spec.clone())).await;
        let old_pid = supervisor.slots[0].child.as_ref().unwrap().pid().unwrap();
        let mut replacement = spec;
        replacement.plugin_root = second.clone();
        supervisor.apply(catalog(replacement)).await;
        let child = supervisor.slots[0].child.as_ref().unwrap();
        assert_ne!(child.pid(), Some(old_pid));
        assert_eq!(supervisor.slots[0].spec.plugin_root, second);
        assert!(!crate::plugin_startup::reap::process_exists(old_pid));
        supervisor.stop_all(STOP_GRACE).await;
    });
}

#[test]
fn emitted_report_distinguishes_gave_up_cap_and_queued_from_reconciled() {
    crate::test_support::block_on_local(async {
        use phux_plugin::activation::{
            ActivationReport, ActivationStatus, REPORT_FILE, ReloadStatus,
        };
        let tmp = tempfile::tempdir().unwrap();
        let socket = tmp.path().join("phux.sock");
        let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let root = CancellationToken::new();
        let mut owner = supervisor(&root, tmp.path());
        let spec = crate::plugin_startup::StartupSpec {
            plugin_id: "failure".into(),
            plugin_name: "Failure".into(),
            plugin_version: "1.0.0".into(),
            startup_id: "web".into(),
            command: vec!["/no/such/startup-program".into()],
            plugin_root: tmp.path().to_path_buf(),
            manifest_hash: 1,
        };
        let catalog = super::StartupCatalog {
            admitted: vec![spec.clone()],
            skipped_cap: vec![spec],
            ..super::StartupCatalog::default()
        };
        let observation = crate::plugin_startup::observation::ObservationWriter::shared(
            &owner.state_dir,
            &socket,
            vec![1; 16],
        );
        owner.observation = Some(observation.clone());
        owner.apply(catalog).await;
        let report_path = owner.state_dir.join(REPORT_FILE);
        let read = || {
            serde_json::from_slice::<ActivationReport>(&std::fs::read(&report_path).unwrap())
                .unwrap()
        };
        assert_eq!(read().entries[0].status, ActivationStatus::Backoff);
        assert_eq!(read().entries[1].status, ActivationStatus::CapSkipped);
        for _ in 0..5 {
            owner.spawn_slot(0, true);
        }
        owner.publish_observation();
        assert_eq!(read().entries[0].status, ActivationStatus::GaveUp);
        assert!(observation.lock().queue_reload());
        assert_eq!(read().reload, ReloadStatus::Pending);
        observation.lock().begin_reload();
        // A second doorbell arriving while retirement awaits cannot be acknowledged
        // as reconciled by the first request's completion.
        assert!(observation.lock().queue_reload());
        observation.lock().reconciled(&owner.catalog);
        observation.lock().publish();
        let pending = read();
        assert_eq!(pending.requested, 2);
        assert_eq!(pending.reconciled, 1);
        assert_eq!(pending.reload, ReloadStatus::Pending);
        owner.stop_all(STOP_GRACE).await;
    });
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

/// A fired exit watch whose first `try_wait` misses the zombie must be
/// polled again on the one-second fallback. That only happens because
/// the watch stores `fired` before it notifies.
///
/// Virtual time stays put until the deferred wait has actually happened.
/// Advancing first, before the sidecar has exited, jumps the clock with
/// no fallback armed yet, and the later one-second sleep is then still
/// in the future.
#[test]
fn fired_watch_is_polled_again_when_the_first_wait_misses() {
    crate::test_support::block_on_local(async {
        tokio::time::pause();
        let tmp = tempfile::tempdir().unwrap();
        let root_dir = tmp.path().join("plugin");
        std::fs::create_dir_all(&root_dir).unwrap();
        let run_log = tmp.path().join("plugin-runs.jsonl");
        let root = CancellationToken::new();
        let (_tx, mut rx) = mpsc::unbounded_channel();
        let mut supervisor = supervisor(&root, tmp.path());
        supervisor.start_fresh(crate::plugin_startup::StartupSpec {
            plugin_id: "plug".to_owned(),
            plugin_name: "Plug".to_owned(),
            plugin_version: "0.1.0".to_owned(),
            startup_id: "web".to_owned(),
            // Alive long enough to arm the watch: macOS kqueue refuses
            // EVFILT_PROC for a process that has already exited.
            command: vec!["/bin/sleep".to_owned(), "0.2".to_owned()],
            plugin_root: root_dir,
            manifest_hash: 1,
        });
        let child = supervisor.slots[0].child.as_ref().unwrap();
        let pid = child.pid().expect("sidecar pid");
        assert!(
            child.has_exit_watch(),
            "the exit watch must be armed before it fires"
        );
        crate::plugin_startup::spawn::DEFER_REAP_PID.store(pid, Ordering::Relaxed);
        let _clear = ClearDefer;
        let task = tokio::task::spawn_local(async move {
            supervisor.serve(&mut rx).await;
        });
        let missed = until_real(std::time::Duration::from_secs(5), || {
            crate::plugin_startup::spawn::DEFER_REAP_PID.load(Ordering::Relaxed) == 0
        })
        .await;
        let early = std::fs::read_to_string(&run_log).unwrap_or_default();
        assert!(
            missed,
            "the first wait never missed the exit within 5s; log={early}"
        );
        assert!(
            !early.contains("exited 0"),
            "the missed wait must not count as reaped yet: {early}"
        );
        // The poll that consumed the defer runs to the next `select`
        // before this task is scheduled again, so the one-second
        // fallback is already armed. Jump past that second and stop
        // short of the three-second rotate deadline.
        tokio::time::advance(std::time::Duration::from_millis(1500)).await;
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        let later = std::fs::read_to_string(&run_log).unwrap_or_default();
        assert!(
            later.contains("exited 0"),
            "the 1s fallback should observe the exit after the watch fired: {later}"
        );
        tokio::time::resume();
        root.cancel();
        task.await.unwrap();
    });
}
