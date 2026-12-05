//! Cancellable hooks: retire the owned group before reaping its leader, and
//! drain output concurrently without letting diagnostic bounds break the child.
use std::io;
use std::process::Stdio;
use std::time::Instant;

use phux_plugin::{CommandSpec, CommandSpecOutput, PluginActionOutcome};
use tokio_util::sync::CancellationToken;

use super::{output::Capture, owned_group::OwnedGroup};

pub(super) async fn run(
    spec: CommandSpec,
    cancel: CancellationToken,
) -> io::Result<CommandSpecOutput> {
    let Some((program, args)) = spec.argv.split_first() else {
        return Err(io::Error::other("empty hook command"));
    };
    if !cfg!(any(target_os = "linux", target_os = "macos")) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "nonreaping hook supervision unavailable",
        ));
    }
    let start = Instant::now();
    let mut command = tokio::process::Command::new(program);
    command
        .args(args)
        // OwnedGroup is the sole cleanup authority. A generic drop-kill must
        // not signal a numeric PID after an unexpected reaping/ownership error.
        .kill_on_drop(false)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(cwd) = &spec.cwd {
        command.current_dir(cwd);
    }
    command.envs(spec.env);
    let mut child = command.spawn()?;
    let mut group = OwnedGroup::new(&child)?;
    let stdout = Capture::start(child.stdout.take());
    let stderr = Capture::start(child.stderr.take());
    let deadline = spec.timeout.unwrap_or(super::HOOK_TIMEOUT);
    let (completed, retired) = tokio::select! {
        biased;
        status = group.wait_exit() => { status?; (true, false) },
        () = cancel.cancelled() => (false, true),
        () = tokio::time::sleep(deadline) => (false, false),
    };
    // Even a successful leader may leave ordinary background descendants. Its
    // unreaped PID still pins the group identity until retirement is complete.
    group.retire()?;
    let status = child.wait().await;
    group.disarm(); // no yield or fallible operation after reaping, before disarm
    let exit_code = status?.code();
    let stdout = stdout.finish().await;
    let stderr = stderr.finish().await;
    let duration_ms = start.elapsed().as_millis();
    if retired {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            CapturedInterruption {
                stdout,
                stderr,
                duration_ms,
            },
        ));
    }
    Ok(CommandSpecOutput {
        outcome: if completed {
            PluginActionOutcome::Completed
        } else {
            PluginActionOutcome::TimedOut
        },
        exit_code,
        stdout,
        stderr,
        duration_ms,
    })
}

#[derive(Debug)]
struct CapturedInterruption {
    stdout: String,
    stderr: String,
    duration_ms: u128,
}

impl std::fmt::Display for CapturedInterruption {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("hook retired by activation replacement")
    }
}
impl std::error::Error for CapturedInterruption {}

/// Keep the original `Interrupted` classification, using the common constructor
/// to normalize captured tails rather than forking its bounded log policy.
pub(super) fn record(
    label: &str,
    plugin: Option<&str>,
    argv: &[String],
    result: &io::Result<CommandSpecOutput>,
) -> phux_plugin::run_log::RunRecord {
    use phux_plugin::run_log::RunRecord;
    let mut record = RunRecord::from_hook(label, plugin, argv, result);
    let captured = result
        .as_ref()
        .err()
        .and_then(io::Error::get_ref)
        .and_then(|error| error.downcast_ref::<CapturedInterruption>());
    let Some(captured) = captured else {
        return record;
    };
    let diagnostics = CommandSpecOutput {
        outcome: PluginActionOutcome::Completed,
        exit_code: None,
        stdout: captured.stdout.clone(),
        stderr: captured.stderr.clone(),
        duration_ms: captured.duration_ms,
    };
    let bounded = RunRecord::from_hook(label, plugin, argv, &Ok(diagnostics));
    // Never copy an outcome/exit code from the normalization-only temporary.
    record.stdout = bounded.stdout;
    record.stderr = bounded.stderr;
    record.duration_ms = bounded.duration_ms;
    record
}
