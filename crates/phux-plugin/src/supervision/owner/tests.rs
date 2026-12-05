use super::{Event, OwnedGroup, OwnedProcess};
use crate::session::SessionOutcome;
use crate::supervision::{Signals, supervise};
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::process::Command;
use tokio::sync::{oneshot, watch};

const WAITING: &str = "sleep 30 & printf '%s %s\\n' $$ $! > owned.pids; touch ready; wait";

fn command(root: &Path, script: &str) -> Command {
    let mut command = Command::new("sh");
    command
        .args(["-c", script])
        .current_dir(root)
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}
fn events(group: &OwnedGroup) -> Vec<Event> {
    group.events.lock().expect("events").clone()
}
async fn ready(root: &Path) -> String {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while !root.join("ready").exists() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "owned script must start"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    std::fs::read_to_string(root.join("owned.pids")).expect("owned PID evidence")
}
async fn stopped(pids: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        let done = pids.split_whitespace().enumerate().all(|(index, pid)| {
            let output = std::process::Command::new("ps")
                .args(["-p", pid, "-o", "stat="])
                .output()
                .expect("inspect owned PID");
            let state = String::from_utf8_lossy(&output.stdout);
            state.trim().is_empty() || (index > 0 && state.trim_start().starts_with('Z'))
        });
        if done {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "leader must reap and ordinary descendant must stop: {pids}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}
fn cannot_signal(group: &Arc<OwnedGroup>) {
    let before = events(group);
    group.kill();
    assert_eq!(
        events(group),
        before,
        "retained Arc cannot issue a numeric signal after disarm/reap"
    );
}

#[tokio::test]
async fn natural_exit_is_observed_without_reaping_then_disarmed_before_reap() {
    let root = tempfile::tempdir().expect("fixture");
    let mut owner = OwnedProcess::spawn(&mut command(root.path(), "exit 7"))
        .await
        .expect("owned child");
    let pid = owner.child.id().expect("reserved PID");
    let group = owner.group();
    let status = tokio::time::timeout(Duration::from_secs(2), owner.observe_exit())
        .await
        .expect("bounded exit observation")
        .expect("exit");
    assert_eq!(status.code(), Some(7));
    assert_eq!(
        super::super::native_exit::peek(pid)
            .expect("still waitable")
            .expect("unreaped exit")
            .code(),
        Some(7)
    );
    assert_eq!(owner.stop_and_reap().await.expect("reap").code(), Some(7));
    assert_eq!(
        events(&group),
        [Event::Kill, Event::Kill, Event::Disarm, Event::Reap]
    );
    assert_eq!(
        super::super::native_exit::peek(pid)
            .expect_err("leader reaped")
            .raw_os_error(),
        Some(nix::libc::ECHILD)
    );
    cannot_signal(&group);
    drop(owner);
    assert_eq!(
        events(&group),
        [
            Event::Kill,
            Event::Kill,
            Event::Disarm,
            Event::Reap,
            Event::OwnerDrop
        ]
    );
    cannot_signal(&group);
}

#[tokio::test]
async fn cancellation_kills_ordinary_descendant_before_disarm_and_leader_reap() {
    let root = tempfile::tempdir().expect("fixture");
    let mut owner = OwnedProcess::spawn(&mut command(root.path(), WAITING))
        .await
        .expect("owned child");
    let group = owner.group();
    let pids = ready(root.path()).await;
    assert!(!owner.stop_and_reap().await.expect("reap").success());
    assert_eq!(
        events(&group),
        [Event::Kill, Event::Kill, Event::Disarm, Event::Reap]
    );
    stopped(&pids).await;
    cannot_signal(&group);
}

#[tokio::test]
async fn abort_revokes_retained_group_before_child_drop_can_reap() {
    let root = tempfile::tempdir().expect("fixture");
    let mut command = command(root.path(), WAITING);
    let (sender, receiver) = oneshot::channel();
    let task = tokio::spawn(async move {
        let owner = OwnedProcess::spawn(&mut command)
            .await
            .expect("owned child");
        assert!(sender.send(owner.group()).is_ok());
        std::future::pending::<()>().await;
        drop(owner);
    });
    let group = receiver.await.expect("owned witness");
    let pids = ready(root.path()).await;
    task.abort();
    assert!(task.await.expect_err("aborted owner").is_cancelled());
    assert_eq!(
        events(&group),
        [Event::Kill, Event::Kill, Event::Disarm, Event::OwnerDrop]
    );
    cannot_signal(&group);
    stopped(&pids).await;
    cannot_signal(&group);
}

#[tokio::test]
async fn injected_exchange_error_uses_same_disarm_before_reap_path() {
    let root = tempfile::tempdir().expect("fixture");
    let command = command(root.path(), WAITING);
    let p = root.path().to_owned();
    let (sender, receiver) = oneshot::channel();
    let (_cancel, cancel_rx) = watch::channel(false);
    let (retire, _) = watch::channel(false);
    let result = supervise(
        command,
        Some(Duration::from_secs(2)),
        false,
        Signals {
            cancel: cancel_rx,
            retire,
        },
        move |pipes, group| async move {
            let pids = ready(&p).await;
            assert!(sender.send((group, pids)).is_ok());
            drop(pipes);
            Err::<(), _>("injected exchange failure".into())
        },
    )
    .await;
    assert_eq!(result.outcome, SessionOutcome::Failed);
    assert!(
        result
            .result
            .expect_err("injected failure")
            .to_string()
            .contains("injected exchange failure")
    );
    let (group, pids) = receiver.await.expect("owned evidence");
    assert_eq!(
        events(&group),
        [
            Event::Kill,
            Event::Kill,
            Event::Disarm,
            Event::Reap,
            Event::OwnerDrop
        ]
    );
    stopped(&pids).await;
    cannot_signal(&group);
}
