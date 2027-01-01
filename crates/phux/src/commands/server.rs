use std::os::fd::AsFd as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use phux_client::blocks::Runs;
use phux_config::socket::{LINE_ONE_SOCKET, default_socket_path, is_line_one};

mod chats;
pub(super) mod ensure;
pub(crate) mod permissions;
mod restart;
mod restore;
mod run;
pub(crate) mod serve;
mod spawn;
mod stand_in;
mod startup;
pub(crate) mod stop;

pub use ensure::ENSURE_TIMEOUT_ENV;
pub(crate) use permissions::{PrivacyService, run as run_permissions};
pub(crate) use restart::start as run_start;
pub use spawn::AUTO_SPAWN_IDLE_ENV;
pub(crate) use spawn::{ensure_server_for_bootstrap, ensure_server_unseeded};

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
            phux_server::upgrade::preflight(blob.into(), &phux_terminal::TerminalEngine)
        })
        .and_then(|()| store_has_room());
    match verdict {
        Ok(()) => {
            use phux_server::upgrade::{
                PREFLIGHT_PASSED, READS_ENGINES, SERVES_ANY_NAME, TAKES_STORE_LOCK,
            };
            let says = [
                PREFLIGHT_PASSED,
                READS_ENGINES,
                SERVES_ANY_NAME,
                TAKES_STORE_LOCK,
                "",
            ];
            crate::output::bytes(says.join("\n").as_bytes());
            ExitCode::SUCCESS
        }
        Err(reason) => {
            crate::output::error_block(reason.lines());
            ExitCode::FAILURE
        }
    }
}

/// Once more for the servers that don't look themselves, up to 2.0.3. Only the
/// command line of the one that asks says which store it has.
fn store_has_room() -> Result<(), String> {
    let asks = i32::try_from(std::os::unix::process::parent_id()).ok();
    let Some(words) = asks.and_then(phux_server::resource::proc_query::process_argv) else {
        return Ok(());
    };
    let Ok(cli) = crate::parse_cli(words) else {
        return Ok(());
    };
    let socket = cli.socket.unwrap_or_else(default_socket_path);
    phux_server::server::store_has_room(&socket)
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

fn ensure_document(
    socket_path: &Path,
    disposition: EnsureDisposition,
    near: bool,
) -> serde_json::Value {
    serde_json::json!({
        "schema_version": ENSURE_SCHEMA_VERSION,
        "running": true,
        "socket": socket_path.display().to_string(),
        "disposition": disposition.as_str(),
        "near": near,
        "cli_version": phux_config::build_name::label(),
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
    if let Some(why) = phux_config::socket::path_too_long(&socket_path) {
        return report_ensure_failure(
            json,
            &socket_path,
            &std::io::Error::new(std::io::ErrorKind::InvalidInput, why),
        );
    }
    match ensure::with_deadline(socket_path.clone(), seed) {
        Ok(disposition) => {
            if json {
                let near = super::build_cli_runtime().and_then(|runtime| {
                    runtime.block_on(super::attach::far::is_near(&socket_path))
                });
                let near = near.unwrap_or(false);
                outln!("{}", ensure_document(&socket_path, disposition, near));
            }
            ExitCode::SUCCESS
        }
        Err(err) => report_ensure_failure(json, &socket_path, &err),
    }
}

fn ensure_accepting(socket_path: &Path, seed: bool) -> std::io::Result<EnsureDisposition> {
    may_be_there(socket_path).map_err(std::io::Error::other)?;
    // Availability-only: the quiet path skips version reconciliation, so a
    // bundled CLI does not re-exec another installation's coordinator.
    crate::commands::verbs::started::ensured(socket_path, || {
        if seed {
            spawn::ensure_server_with(socket_path, spawn::Seed::Configured, true, false)
        } else {
            ensure_server_unseeded(socket_path, true)
        }
    })
}

/// The one name that no 2.0 server has.
fn not_of_1x(socket: &Path) -> Result<(), String> {
    if is_line_one(socket) {
        let at = socket.display();
        return Err(format!(
            "a socket called `{LINE_ONE_SOCKET}` is one of phux 1.x, and so {at} is"
        ));
    }
    Ok(())
}

/// Whether a 2.0 server is on `socket`, or may start there.
fn may_be_there(socket: &Path) -> Result<(), String> {
    not_of_1x(socket)?;
    match Runs::at(socket) {
        Runs::Other(pid) => Err(format!(
            "something that is not phux 2.0 answers at {} (pid {pid})",
            socket.display()
        )),
        Runs::Nothing | Runs::Two => Ok(()),
    }
}

/// Run `phux server` as parsed. `--ensure` returned before tracing, in
/// `crate::run`; `server permissions` needs no server.
pub(crate) fn run(args: crate::commands::ServerArgs, socket: Option<PathBuf>) -> ExitCode {
    match args.action {
        Some(crate::commands::ServerAction::Permissions { itself: true, .. }) => {
            outln!("{}", phux_server::permissions_here());
            return ExitCode::SUCCESS;
        }
        Some(crate::commands::ServerAction::Permissions { json, open, .. }) => {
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
    let at = socket.clone().unwrap_or_else(default_socket_path);
    // Nobody is asked who is there: after an upgrade that is this very process.
    if let Err(why) = not_of_1x(&at) {
        error!("server: {why}");
        return ExitCode::FAILURE;
    }
    if let Some(program) = stand_in::beside() {
        return stand_in::run(&program);
    }
    serve::run(&args, socket)
}

#[cfg(test)]
mod tests;
