use super::session_runtime::{fixture, request};
use phux_plugin::wire::{Capability, EffectReply, EffectResult};
use phux_plugin::{SessionOutcome, start_action_session};
use std::time::Duration;

const WAITING: &str = r#"
set -eu
read hello
sleep 30 & descendant=$!
printf '%s %s\n' "$$" "$descendant" > owned.pids
printf '%s\n' '{"type":"request","id":1,"effect":{"effect":"notify","message":"ready"}}'
read reply
wait
"#;

fn owned_pids(directory: &tempfile::TempDir) -> Vec<String> {
    std::fs::read_to_string(directory.path().join("owned.pids"))
        .expect("recorded owned PIDs")
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

fn running(pid: &str) -> bool {
    let output = std::process::Command::new("ps")
        .args(["-p", pid, "-o", "stat="])
        .output()
        .expect("inspect only recorded PID");
    let state = String::from_utf8_lossy(&output.stdout);
    // A dead reparented descendant may remain a zombie until the OS reaper runs.
    output.status.success() && !state.trim().is_empty() && !state.trim_start().starts_with('Z')
}

async fn assert_stopped(pids: &[String]) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        if pids.iter().all(|pid| !running(pid)) {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "owned child/descendant still running: {pids:?}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn cancellation_reaps_child_and_stops_only_owned_descendants() {
    let (directory, config) = fixture(WAITING);
    let mut session =
        start_action_session(&config, &request(), &[Capability::ClientNotify]).expect("start");
    session.next_request().await.expect("child ready");
    let pids = owned_pids(&directory);
    session.cancel();
    let result = session.finish().await.expect("cleanup");
    assert_eq!(result.outcome, SessionOutcome::Cancelled);
    assert_stopped(&pids).await;
    assert!(
        session
            .try_reply(EffectReply {
                id: 1,
                result: EffectResult::Stale {
                    reason: "retired".into()
                }
            })
            .is_err()
    );
}

#[tokio::test]
async fn timeout_includes_ui_wait_and_reaps_descendants() {
    let (directory, config) = fixture(WAITING);
    let mut invocation = request();
    invocation.timeout = Some(Duration::from_secs(1));
    let mut session =
        start_action_session(&config, &invocation, &[Capability::ClientNotify]).expect("start");
    session.next_request().await.expect("child ready");
    let pids = owned_pids(&directory);
    let result = session.finish().await.expect("cleanup");
    assert_eq!(result.outcome, SessionOutcome::TimedOut, "{result:?}");
    assert_stopped(&pids).await;
}

#[tokio::test]
async fn dropping_owner_retires_pending_work_and_descendants() {
    let (directory, config) = fixture(WAITING);
    let mut session =
        start_action_session(&config, &request(), &[Capability::ClientNotify]).expect("start");
    session.next_request().await.expect("child ready");
    let pids = owned_pids(&directory);
    drop(session);
    assert_stopped(&pids).await;
}

#[tokio::test]
async fn successful_completion_does_not_leave_background_descendants_or_pipe_hangs() {
    let (directory, config) = fixture(
        r#"
read hello
sleep 30 & descendant=$!
printf '%s %s\n' "$$" "$descendant" > owned.pids
printf '%s\n' '{"type":"complete","message":"done"}'
"#,
    );
    let mut session = start_action_session(&config, &request(), &[]).expect("start");
    let result = session.finish().await.expect("cleanup");
    assert_eq!(result.outcome, SessionOutcome::Completed, "{result:?}");
    assert_stopped(&owned_pids(&directory)).await;
}

#[tokio::test]
async fn malformed_frame_retires_the_child_group() {
    let (directory, config) = fixture(
        r#"
read hello
sleep 30 & descendant=$!
printf '%s %s\n' "$$" "$descendant" > owned.pids
printf 'broken\n'
wait
"#,
    );
    let mut session = start_action_session(&config, &request(), &[]).expect("start");
    let result = session.finish().await.expect("cleanup");
    assert_eq!(result.outcome, SessionOutcome::Failed);
    assert_stopped(&owned_pids(&directory)).await;
}
