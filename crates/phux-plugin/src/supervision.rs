//! The owner of an action's process and group: direct-child exit, cancellation,
//! bounded draining and awaited cleanup.
use std::future::Future;
use std::pin::Pin;
use std::process::{ExitStatus, Stdio};
use std::sync::Arc;
use std::time::Duration;
use tokio::process::{ChildStdin, ChildStdout, Command};

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod native_exit;
mod owner;
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests;
pub(crate) use owner::OwnedGroup;
use owner::OwnedProcess;
use tokio::sync::watch;

/// How a supervised child came to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ending {
    Completed,
    /// Its owner retired it.
    Cancelled,
    TimedOut,
    Failed,
}

pub(crate) struct Signals {
    pub cancel: watch::Receiver<bool>,
    pub retire: watch::Sender<bool>,
}

pub(crate) struct Supervised<T> {
    pub outcome: Ending,
    pub exit_code: Option<i32>,
    pub result: std::io::Result<T>,
}

type Failure = (Ending, std::io::Error);
type Terminal<T> = Result<(ExitStatus, T), Failure>;
const EXIT_DRAIN_TIMEOUT: Duration = Duration::from_millis(500);

pub(crate) struct ChildPipes {
    pub stdin: ChildStdin,
    pub stdout: ChildStdout,
    pub stderr: tokio::process::ChildStderr,
}

pub(crate) async fn supervise<T, F, Fut>(
    mut command: Command,
    deadline: Option<Duration>,
    signals: Signals,
    exchange: F,
) -> Supervised<T>
where
    F: FnOnce(ChildPipes, Arc<OwnedGroup>) -> Fut,
    Fut: Future<Output = Result<T, String>>,
{
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut observed_exit = None;
    let retire = signals.retire.clone();
    let result = lifecycle(command, deadline, signals, exchange, &mut observed_exit).await;
    let _ = retire.send(true);
    match result {
        Ok((status, value)) => Supervised {
            outcome: Ending::Completed,
            exit_code: status.code(),
            result: Ok(value),
        },
        Err((outcome, error)) => Supervised {
            outcome,
            exit_code: observed_exit,
            result: Err(error),
        },
    }
}

async fn lifecycle<T, F, Fut>(
    mut command: Command,
    deadline: Option<Duration>,
    mut signals: Signals,
    exchange: F,
    observed_exit: &mut Option<i32>,
) -> Terminal<T>
where
    F: FnOnce(ChildPipes, Arc<OwnedGroup>) -> Fut,
    Fut: Future<Output = Result<T, String>>,
{
    if *signals.cancel.borrow() {
        return Err(cancelled());
    }
    let mut owner = OwnedProcess::spawn(&mut command).await.map_err(io_failed)?;
    let group = owner.group();
    let result = match owner.take_pipes() {
        Ok(pipes) => {
            watch_child(
                &mut owner,
                &group,
                deadline,
                &mut signals,
                exchange(pipes, group.clone()),
                observed_exit,
            )
            .await
        }
        Err(error) => Err(io_failed(error)),
    };
    match owner.stop_and_reap().await {
        Ok(status) => {
            *observed_exit = status.code();
            result
        }
        Err(error) => Err(io_failed(error)),
    }
}

async fn watch_child<T>(
    owner: &mut OwnedProcess,
    group: &OwnedGroup,
    deadline: Option<Duration>,
    signals: &mut Signals,
    exchange: impl Future<Output = Result<T, String>>,
    observed_exit: &mut Option<i32>,
) -> Terminal<T> {
    let deadline = wait_deadline(deadline);
    tokio::pin!(exchange, deadline);
    tokio::select! {
        biased;
        _ = signals.cancel.changed() => Err(cancelled()),
        status = owner.observe_exit() => after_exit(status.map_err(io_failed)?, group, &signals.retire, observed_exit, &mut exchange).await,
        () = &mut deadline => Err(timed_out()),
        result = &mut exchange => {
            // The exchange watches `cancel` too, and may be first to see it.
            let value = result.map_err(|error| {
                if *signals.cancel.borrow() { cancelled() } else { failed(error) }
            })?;
            let status = wait_for_exit(owner, &mut signals.cancel, deadline.as_mut()).await?;
            after_exit(status, group, &signals.retire, observed_exit, async { Ok(value) }).await
        },
    }
}

async fn wait_deadline(deadline: Option<Duration>) {
    if let Some(deadline) = deadline {
        tokio::time::sleep(deadline).await;
    } else {
        std::future::pending::<()>().await;
    }
}

async fn wait_for_exit(
    owner: &mut OwnedProcess,
    cancel: &mut watch::Receiver<bool>,
    deadline: Pin<&mut impl Future<Output = ()>>,
) -> Result<ExitStatus, Failure> {
    tokio::select! {
        biased;
        _ = cancel.changed() => Err(cancelled()),
        status = owner.observe_exit() => status.map_err(io_failed),
        () = deadline => Err(timed_out()),
    }
}

async fn after_exit<T>(
    status: ExitStatus,
    group: &OwnedGroup,
    retire: &watch::Sender<bool>,
    observed_exit: &mut Option<i32>,
    exchange: impl Future<Output = Result<T, String>>,
) -> Terminal<T> {
    *observed_exit = status.code();
    let _ = retire.send(true);
    group.kill();
    let protocol = tokio::time::timeout(EXIT_DRAIN_TIMEOUT, exchange)
        .await
        .unwrap_or_else(|_| Err("stdio did not drain within the post-exit bound".into()));
    protocol.map(|value| (status, value)).map_err(failed)
}

const fn io_failed(error: std::io::Error) -> Failure {
    (Ending::Failed, error)
}
fn failed(error: impl std::fmt::Display) -> Failure {
    io_failed(std::io::Error::other(error.to_string()))
}
fn cancelled() -> Failure {
    (
        Ending::Cancelled,
        std::io::Error::new(std::io::ErrorKind::Interrupted, "invocation owner retired"),
    )
}
fn timed_out() -> Failure {
    (
        Ending::TimedOut,
        std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "plugin action deadline expired",
        ),
    )
}
