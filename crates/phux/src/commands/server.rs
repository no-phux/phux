use std::os::fd::AsFd as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use phux_config::socket::{LINE_TWO_SOCKET, default_socket_path, is_line_two};

pub(super) mod ensure;
pub(crate) mod permissions;
mod restart;
mod restore;
mod run;
mod spawn;
mod startup;
mod stop;
pub(crate) mod two;

pub use ensure::ENSURE_TIMEOUT_ENV;
pub(crate) use permissions::{PrivacyService, run as run_permissions};
pub use spawn::AUTO_SPAWN_IDLE_ENV;
<<<<<<< HEAD
pub(crate) use spawn::{ensure_server_for_bootstrap, ensure_server_unseeded};
||||||| bde7d2f5b
pub(crate) use spawn::{ensure_server, ensure_server_for_bootstrap, ensure_server_unseeded};
=======
pub(crate) use spawn::{ensure_server, ensure_server_for_bootstrap, ensure_server_unseeded};
#[cfg(feature = "line2")]
pub use two::programs;
>>>>>>> origin/bloodtui/switch-d

/// How long the auto-spawn path waits for a fresh server to accept. Bind is
/// sub-ms on a healthy system, but startup first waits up to 3s for the
/// state directory's audit lock while another server shares it; a shorter
/// deadline gave up on a server about to accept and spawned a duplicate.
/// A server that exits early is noticed at once, so failures stay fast.
const AUTO_SPAWN_SOCKET_TIMEOUT: Duration = Duration::from_secs(6);

/// Slow-path cadence for socket transitions and the spawn lock.
const AUTO_SPAWN_POLL_INTERVAL: Duration = Duration::from_millis(25);

/// Notice quick starts and stops within a few milliseconds, then back off
/// to the normal cadence while a slow server waits on locks or drains panes.
pub(super) fn socket_poll_interval(elapsed: Duration) -> Duration {
    (elapsed / 6).clamp(Duration::from_millis(4), AUTO_SPAWN_POLL_INTERVAL)
}

/// How long a client waits for the spawn lock before spawning unserialised:
/// long enough to observe the holder's spawn, short enough not to hang.
const SPAWN_LOCK_TIMEOUT: Duration = Duration::from_secs(5);

/// Version of the `phux server --ensure --json` availability document.
pub(crate) const ENSURE_SCHEMA_VERSION: u8 = 1;

/// Answer a running server that is about to re-exec into this binary: could
/// this image resume from the blob on stdin? The server refuses the upgrade
/// on a failure here, while every pane is still alive.
pub(crate) fn answer_upgrade_preflight() -> ExitCode {
    let verdict = std::io::stdin()
        .as_fd()
        .try_clone_to_owned()
        .map_err(|error| format!("read upgrade blob: {error}"))
        .and_then(|blob| {
            phux_server::upgrade::blob::preflight(blob.into(), &phux_terminal::TerminalEngine)
        });
    match verdict {
        Ok(()) => {
            use phux_server::upgrade::blob::{PREFLIGHT_PASSED, READS_ENGINES};
            crate::output::bytes(format!("{PREFLIGHT_PASSED}\n{READS_ENGINES}\n").as_bytes());
            ExitCode::SUCCESS
        }
        Err(reason) => {
            crate::output::error_block(reason.lines());
            ExitCode::FAILURE
        }
    }
}

/// Which owner made the selected socket available. `--ensure` proves only
/// that the socket accepts; HELLO still negotiates protocol and features.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EnsureDisposition {
    /// The socket accepted before startup coordination was needed.
    Reused,
    /// Another caller made it available while this caller waited for the lock.
    Joined,
    /// A pending `service install --adopt` handover started the supervisor.
    SupervisedStarted,
    /// This process launched the detached server directly.
    DaemonStarted,
}

impl EnsureDisposition {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Reused => "reused",
            Self::Joined => "joined",
            Self::SupervisedStarted => "supervised_started",
            Self::DaemonStarted => "daemon_started",
        }
    }
}

fn ensure_document(socket_path: &Path, disposition: EnsureDisposition) -> serde_json::Value {
    serde_json::json!({
        "schema_version": ENSURE_SCHEMA_VERSION,
        "running": true,
        "socket": socket_path.display().to_string(),
        "disposition": disposition.as_str(),
        "cli_version": env!("PHUX_VERSION_LABEL"),
        "server_log": phux_config::instance::server_log_path(),
    })
}

fn report_ensure_failure(json: bool, socket_path: &Path, err: &std::io::Error) -> ExitCode {
    if !json {
        error!("server --ensure: {}: {err}", socket_path.display());
        return ExitCode::FAILURE;
    }

    let code = match err.kind() {
        std::io::ErrorKind::TimedOut => super::json_err::codes::SERVER_START_TIMEOUT,
        std::io::ErrorKind::Interrupted => super::json_err::codes::SERVER_START_CANCELLED,
        _ => super::json_err::codes::SERVER_START_FAILED,
    };
    let log_path = phux_config::instance::server_log_path();
    let error = super::json_err::CliError::new(
        code,
        format!(
            "could not make the local server available at {}: {err}",
            socket_path.display()
        ),
        format!(
            "retry; inspect {}; run `phux config check` and `phux doctor`",
            log_path.display()
        ),
    );
    super::json_err::emit(true, &error, 1)
}

/// Noninteractive counterpart of naked `phux`'s coordinator startup. A
/// server it starts seeds naked `phux`'s session unless `seed` is false
/// (`--no-seed`): an app that picks its own session wants none made for it.
pub(crate) fn run_ensure(socket: Option<PathBuf>, json: bool, seed: bool) -> ExitCode {
    let socket_path = socket.unwrap_or_else(default_socket_path);
    if let Err(err) = phux_server::runtime::validate_socket_path_len(&socket_path) {
        return report_ensure_failure(
            json,
            &socket_path,
            &std::io::Error::new(std::io::ErrorKind::InvalidInput, err),
        );
    }
    match ensure::with_deadline(socket_path.clone(), seed) {
        Ok(disposition) => {
            if json {
                outln!("{}", ensure_document(&socket_path, disposition));
            }
            ExitCode::SUCCESS
        }
        Err(err) => report_ensure_failure(json, &socket_path, &err),
    }
}

fn ensure_accepting(socket_path: &Path, seed: bool) -> std::io::Result<EnsureDisposition> {
    of_two(socket_path).map_err(std::io::Error::other)?;
    // Availability-only: the quiet path skips version reconciliation, so a
    // bundled CLI does not re-exec another installation's coordinator.
    crate::commands::two::started::ensured(socket_path, || {
        if seed {
            spawn::ensure_server_with(socket_path, spawn::Seed::Configured, true, false)
        } else {
            ensure_server_unseeded(socket_path, true)
        }
    })
}

/// Every client tells a server by the name of its socket.
fn of_two(socket: &Path) -> Result<(), String> {
    if is_line_two(socket) {
        return Ok(());
    }
    Err(format!(
        "the socket of a phux server is called `{LINE_TWO_SOCKET}`, and not as {}",
        socket.display()
    ))
}

/// Run `phux server` as parsed. `--ensure` returned before tracing, in
/// `crate::run`; `server permissions` needs no server.
pub(crate) fn run(args: crate::commands::ServerArgs, socket: Option<PathBuf>) -> ExitCode {
    match args.action {
        Some(crate::commands::ServerAction::Permissions { json, open }) => {
            return run_permissions(socket, json.json, open);
        }
        Some(crate::commands::ServerAction::Restart { json }) => {
            return restart::run(socket, json.json);
        }
        Some(crate::commands::ServerAction::Restore {
            from,
            empty,
            from_1x,
            yes,
            json,
        }) => {
            let wanted = restore::Wanted {
                from,
                empty,
                from_1x,
            };
            return restore::run(socket, wanted, yes, json.json);
        }
        Some(crate::commands::ServerAction::Stop { yes, json }) => {
            return stop::run(socket, yes, json.json);
        }
        None => {}
    }
    if let Err(why) = socket.as_deref().map_or(Ok(()), of_two) {
        error!("server: {why}");
        return ExitCode::FAILURE;
    }
    two::run(&args, socket)
}

#[cfg(test)]
mod tests;
