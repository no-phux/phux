//! The single child owner observes exit independently of pipe lifetimes. Pipes
//! may outlive their direct child when ordinary descendants inherit them.
use super::{ChildPipes, OwnedGroup, SessionSpec, execute, spawn};
use crate::session::{SessionOutcome, Worker};
use std::future::Future;
use std::pin::Pin;
use std::process::ExitStatus;
use std::time::Duration;
use tokio::process::Child;
use tokio::sync::watch;
use tokio::time::Sleep;

type Terminal = Result<(Option<i32>, String), (SessionOutcome, String)>;

// Exit is already known: do not let inherited/detached pipe holders turn an
// actual failed exit into a session timeout. Frames/output retain normal limits.
const EXIT_DRAIN_TIMEOUT: Duration = Duration::from_millis(500);

pub(super) async fn lifecycle(
    spec: &SessionSpec,
    worker: &mut Worker,
    diagnostics: &mut String,
    observed_exit: &mut Option<i32>,
) -> Terminal {
    let mut cancel = worker.cancel.clone();
    if *cancel.borrow() {
        return Err(cancelled());
    }
    let mut child = spawn(spec).map_err(failed)?;
    let group = OwnedGroup::new(&child).map_err(failed)?;
    let result = watch_child(
        spec,
        worker,
        diagnostics,
        &mut child,
        &group,
        &mut cancel,
        observed_exit,
    )
    .await;
    // All paths retain ownership until cleanup is awaited, including when a
    // cancelled/drain-limited exchange future was dropped.
    *observed_exit = stop_child(&mut child, &group).await;
    group.disarm();
    result
}

async fn watch_child(
    spec: &SessionSpec,
    worker: &mut Worker,
    diagnostics: &mut String,
    child: &mut Child,
    group: &OwnedGroup,
    cancel: &mut watch::Receiver<bool>,
    observed_exit: &mut Option<i32>,
) -> Terminal {
    let pipes = ChildPipes::take(child).map_err(failed)?;
    let retire = worker.retire.clone();
    let exchange = execute(spec, worker, diagnostics, pipes, group);
    let deadline = tokio::time::sleep(spec.deadline);
    tokio::pin!(exchange, deadline);
    tokio::select! {
        biased;
        _ = cancel.changed() => Err(cancelled()),
        status = child.wait() => after_exit(status.map_err(failed)?, group, &retire, observed_exit, &mut exchange).await,
        () = &mut deadline => Err(timed_out()),
        result = &mut exchange => {
            let message = result.map_err(failed)?;
            let status = wait_for_exit(child, cancel, deadline.as_mut()).await?;
            after_exit(status, group, &retire, observed_exit, async { Ok(message) }).await
        },
    }
}

async fn wait_for_exit(
    child: &mut Child,
    cancel: &mut watch::Receiver<bool>,
    deadline: Pin<&mut Sleep>,
) -> Result<ExitStatus, (SessionOutcome, String)> {
    tokio::select! {
        biased;
        _ = cancel.changed() => Err(cancelled()),
        status = child.wait() => status.map_err(failed),
        () = deadline => Err(timed_out()),
    }
}

async fn after_exit(
    status: ExitStatus,
    group: &OwnedGroup,
    retire: &watch::Sender<bool>,
    observed_exit: &mut Option<i32>,
    exchange: impl Future<Output = Result<String, String>>,
) -> Terminal {
    *observed_exit = status.code();
    // Fence UI immediately. The protocol may still contain a valid buffered
    // Complete, so drain it rather than treating wait-readiness as missing Complete.
    let _ = retire.send(true);
    group.kill();
    let protocol = tokio::time::timeout(EXIT_DRAIN_TIMEOUT, exchange)
        .await
        .unwrap_or_else(|_| Err("stdio did not drain within the post-exit bound".into()));
    exit_result(status, protocol)
}

fn exit_result(status: ExitStatus, protocol: Result<String, String>) -> Terminal {
    if !status.success() {
        let detail = protocol
            .err()
            .map_or_else(String::new, |error| format!("; {error}"));
        return Err(failed(format!("action child exited with {status}{detail}")));
    }
    protocol
        .map(|message| (status.code(), message))
        .map_err(failed)
}

async fn stop_child(child: &mut Child, group: &OwnedGroup) -> Option<i32> {
    group.kill();
    let _ = child.kill().await;
    let code = child.wait().await.ok().and_then(|status| status.code());
    // Reap the direct child before the final signal: a fork racing the first
    // group signal can inherit no pending SIGKILL, but the parent cannot fork now.
    group.kill();
    code
}

fn failed(error: impl std::fmt::Display) -> (SessionOutcome, String) {
    (SessionOutcome::Failed, error.to_string())
}
fn cancelled() -> (SessionOutcome, String) {
    (SessionOutcome::Cancelled, "invocation owner retired".into())
}
fn timed_out() -> (SessionOutcome, String) {
    (
        SessionOutcome::TimedOut,
        "stdio-v1 session deadline expired".into(),
    )
}
