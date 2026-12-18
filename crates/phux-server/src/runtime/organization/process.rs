//! Headless executions own a child, with no terminal or projection actor.

use std::ffi::CString;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::Stdio;

use phux_core::{ExitOutcome, ProcessLaunch};
use phux_protocol::wire::frame::MAX_LAUNCH_LIST;
use tokio::process::{Child, Command};
use tokio_util::sync::CancellationToken;

use crate::reconcile::proc_identity;
use crate::state::{ActivationToken, ExecutionStop, SharedState};

pub(super) fn launch(
    state: &SharedState,
    token: ActivationToken,
    spec: &ProcessLaunch,
    root_token: &CancellationToken,
) -> Result<(), String> {
    if root_token.is_cancelled() || state.with(crate::state::ServerState::shutting_down) {
        return Err("server is shutting down".into());
    }
    let child = spawn(spec)?;
    // Capture identity before wait can release the pid for reuse.
    let proc = child
        .id()
        .and_then(|pid| i32::try_from(pid).ok())
        .and_then(proc_identity);
    let stop = ExecutionStop {
        force: root_token.child_token(),
        graceful: CancellationToken::new(),
    };
    let shutdown = stop.clone();
    let owner = state.clone();
    state.with_mut(|s| {
        s.activation_started(token, proc);
        s.resources_mut()
            .supervise_execution(token, stop, async move {
                let outcome = reap(child, &shutdown).await;
                owner.with_mut(|s| {
                    s.resources_mut().execution_ended(token);
                    s.activation_ended(token, outcome, false);
                });
            });
    });
    Ok(())
}

fn spawn(spec: &ProcessLaunch) -> Result<Child, String> {
    let Some(program) = spec.argv.first() else {
        return Err("process requires a program".into());
    };
    if !Path::new(program).is_absolute() {
        return Err("process program must be absolute".into());
    }
    let Some(cwd) = spec.cwd.as_deref().filter(|path| path.is_absolute()) else {
        return Err("process cwd must be absolute".into());
    };
    let argv = strings(spec.argv.iter().cloned())?;
    let env = strings(spec.env.iter().map(|(k, v)| format!("{k}={v}")))?;
    let mut command = Command::new(program);
    command
        .current_dir(cwd)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    // SAFETY: only stack storage and async-signal-safe syscalls after fork.
    // The captured strings own both null-terminated arrays' pointees. execve
    // avoids execvp's implicit shell fallback for an unrecognized executable.
    unsafe {
        command.pre_exec(move || {
            nix::unistd::setsid()?;
            let arguments = pointers(&argv);
            let vars = pointers(&env);
            libc::execve(arguments[0], arguments.as_ptr(), vars.as_ptr());
            Err(std::io::Error::last_os_error())
        });
    }
    command.spawn().map_err(|error| error.to_string())
}

fn strings(values: impl ExactSizeIterator<Item = String>) -> Result<Vec<CString>, String> {
    if values.len() > MAX_LAUNCH_LIST {
        return Err("process argument or environment list is too large".into());
    }
    values
        .map(|s| CString::new(s).map_err(|e| e.to_string()))
        .collect()
}

fn pointers(values: &[CString]) -> [*const libc::c_char; MAX_LAUNCH_LIST + 1] {
    let mut pointers = [std::ptr::null(); MAX_LAUNCH_LIST + 1];
    for (slot, value) in pointers.iter_mut().zip(values) {
        *slot = value.as_ptr();
    }
    pointers
}

fn signal_group(child: &Child, signal: nix::sys::signal::Signal) {
    // setsid made this child the leader. Its PID cannot be reused until we wait.
    if let Some(pid) = child.id().and_then(|n| i32::try_from(n).ok()) {
        let _ = nix::sys::signal::killpg(nix::unistd::Pid::from_raw(pid), signal);
    }
}

async fn stop_child(child: &mut Child, stop: &ExecutionStop) {
    use nix::sys::signal::Signal;
    if !stop.force.is_cancelled() {
        signal_group(child, Signal::SIGTERM);
        let _ = tokio::time::timeout(super::ORPHAN_GRACE, stop.force.cancelled()).await;
    }
    signal_group(child, Signal::SIGKILL);
    if let Err(error) = child.start_kill() {
        tracing::warn!(%error, "could not stop headless child");
    }
}

async fn reap(mut child: Child, shutdown: &ExecutionStop) -> ExitOutcome {
    let completed = tokio::select! {
        biased;
        result = child.wait() => Some(result),
        () = shutdown.force.cancelled() => None,
        () = shutdown.graceful.cancelled() => None,
    };
    let result = if let Some(result) = completed {
        result
    } else {
        stop_child(&mut child, shutdown).await;
        child.wait().await
    };
    match result {
        Ok(status) => ExitOutcome {
            status: status.code(),
            signal: status.signal(),
        },
        Err(error) => {
            tracing::warn!(%error, "could not reap headless child");
            ExitOutcome::UNKNOWN
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn executable_text_without_an_interpreter_is_refused() -> std::io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir()?;
        let program = dir.path().join("plain-text");
        std::fs::write(&program, b"exit 0\n")?;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700))?;
        assert!(
            spawn(&ProcessLaunch {
                argv: vec![program.display().to_string()],
                cwd: Some(dir.path().to_owned()),
                env: Vec::new(),
            })
            .is_err()
        );
        Ok(())
    }

    #[tokio::test]
    async fn only_explicit_environment_reaches_the_child() -> Result<(), String> {
        for (env, code) in [(Vec::new(), 1), (vec![("HOME".into(), "/".into())], 0)] {
            let child = spawn(&ProcessLaunch {
                argv: vec!["/usr/bin/printenv".into(), "HOME".into()],
                cwd: Some("/".into()),
                env,
            })?;
            let outcome = reap(child, &ExecutionStop::default()).await;
            assert_eq!(outcome, ExitOutcome::exited(code));
        }
        Ok(())
    }

    #[tokio::test]
    async fn shutdown_reaps_the_isolated_child() -> Result<(), Box<dyn std::error::Error>> {
        let child = spawn(&ProcessLaunch {
            argv: vec!["/bin/sleep".into(), "30".into()],
            cwd: Some("/".into()),
            env: Vec::new(),
        })?;
        let pid = nix::unistd::Pid::from_raw(i32::try_from(child.id().ok_or("missing pid")?)?);
        assert_eq!(nix::unistd::getsid(Some(pid))?, pid);
        assert_eq!(nix::unistd::getpgid(Some(pid))?, pid);
        let shutdown = ExecutionStop::default();
        shutdown.force.cancel();
        let outcome =
            tokio::time::timeout(std::time::Duration::from_secs(2), reap(child, &shutdown)).await?;
        assert_eq!(outcome, ExitOutcome::signaled(libc::SIGKILL));
        Ok(())
    }
}
