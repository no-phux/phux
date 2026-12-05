//! Cancellable, bounded hook processes. Only this invocation's unreaped child
//! group may be signalled; a reaped PID is never used as cleanup authority.
use std::io;
use std::process::Stdio;
use std::time::{Duration, Instant};

use phux_plugin::{CommandSpec, CommandSpecOutput, PluginActionOutcome};
use tokio::io::{AsyncRead, AsyncReadExt as _};
use tokio_util::sync::CancellationToken;

struct OwnedGroup(Option<nix::unistd::Pid>);
impl Drop for OwnedGroup {
    fn drop(&mut self) {
        if let Some(pid) = self.0.take() {
            let _ = nix::sys::signal::killpg(pid, nix::sys::signal::Signal::SIGKILL);
        }
    }
}

struct Capture(tokio::task::JoinHandle<String>);
impl Drop for Capture {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(super) async fn run(
    spec: CommandSpec,
    cancel: CancellationToken,
) -> io::Result<CommandSpecOutput> {
    let Some((program, args)) = spec.argv.split_first() else {
        return Err(io::Error::other("empty hook command"));
    };
    let start = Instant::now();
    let mut command = tokio::process::Command::new(program);
    command
        .args(args)
        .kill_on_drop(true)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(cwd) = &spec.cwd {
        command.current_dir(cwd);
    }
    command.envs(spec.env);
    let mut child = command.spawn()?;
    let mut group = OwnedGroup(
        child
            .id()
            .and_then(|pid| i32::try_from(pid).ok())
            .map(nix::unistd::Pid::from_raw),
    );
    let stdout = Capture(tokio::task::spawn_local(capture(child.stdout.take())));
    let stderr = Capture(tokio::task::spawn_local(capture(child.stderr.take())));
    let deadline = spec.timeout.unwrap_or(super::HOOK_TIMEOUT);
    let (status, retired) = tokio::select! {
        biased;
        status = child.wait() => (Some(status), false),
        () = cancel.cancelled() => (None, true),
        () = tokio::time::sleep(deadline) => (None, false),
    };
    let timed_out = status.is_none();
    let exit_code = if let Some(status) = status {
        // wait has reaped the leader: never signal a possibly reused pgid.
        group.0 = None;
        status?.code()
    } else {
        drop(group);
        child.wait().await?.code()
    };
    let output = CommandSpecOutput {
        outcome: if timed_out {
            PluginActionOutcome::TimedOut
        } else {
            PluginActionOutcome::Completed
        },
        exit_code,
        stdout: finish_capture(stdout).await,
        stderr: finish_capture(stderr).await,
        duration_ms: start.elapsed().as_millis(),
    };
    if retired {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "hook retired by activation replacement",
        ));
    }
    Ok(output)
}

async fn capture<R: AsyncRead + Unpin>(pipe: Option<R>) -> String {
    let Some(pipe) = pipe else {
        return String::new();
    };
    let mut bytes = Vec::new();
    let _ = pipe.take(64 * 1024).read_to_end(&mut bytes).await;
    String::from_utf8_lossy(&bytes).into_owned()
}

async fn finish_capture(mut task: Capture) -> String {
    if let Ok(Ok(text)) = tokio::time::timeout(Duration::from_millis(100), &mut task.0).await {
        text
    } else {
        String::new()
    }
}
