use std::os::fd::AsFd as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use phux_config::socket::{default_socket_path, is_line_two};

pub(super) mod ensure;
pub(crate) mod permissions;
mod restart;
#[cfg(feature = "line2")]
mod restore;
mod run;
mod spawn;
mod startup;
mod stop;
#[cfg(feature = "line2")]
pub(crate) mod two;

pub use ensure::ENSURE_TIMEOUT_ENV;
pub(crate) use permissions::{PrivacyService, run as run_permissions};
pub(crate) use restart::start as run_start;
pub(crate) use run::run_server;
pub use spawn::AUTO_SPAWN_IDLE_ENV;
pub(crate) use spawn::{ensure_server, ensure_server_for_bootstrap, ensure_server_unseeded};
#[cfg(feature = "line2")]
pub use two::programs;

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
        "cli_version": phux_config::build_name::label(),
        "server_log": phux_config::instance::server_log_path(),
    })
}

fn report_ensure_failure(json: bool, socket_path: &Path, err: &std::io::Error) -> ExitCode {
    let other = err
        .get_ref()
        .and_then(|err| err.downcast_ref::<OtherMajor>());
    if let Some(OtherMajor(message)) = other {
        let pid = super::diagnostics::server_pid(socket_path);
        let lines = phux_client::explain::other_version_lines(socket_path, message, pid);
        if !json {
            crate::output::error_block(lines.iter().map(String::as_str));
            return ExitCode::FAILURE;
        }
        let (first, rest) = lines
            .split_first()
            .map_or((String::new(), &[][..]), |(a, b)| (a.clone(), b));
        let error = super::json_err::CliError::new(
            super::json_err::codes::TRANSPORT,
            first,
            rest.join("; "),
        );
        return super::json_err::emit(true, &error, 1);
    }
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
    // Availability-only: the quiet path skips version reconciliation, so a
    // bundled CLI does not re-exec another installation's coordinator.
    let ensure = || {
        if seed {
            spawn::ensure_server_with(socket_path, spawn::Seed::Configured, true, false)
        } else {
            ensure_server_unseeded(socket_path, true)
        }
    };
    #[cfg(feature = "line2")]
    if is_line_two(socket_path) {
        return crate::commands::two::started::ensured(socket_path, ensure);
    }
    let disposition = ensure()?;
    // The probe calls permission errors "Live" (to avoid unlinking another
    // user's socket); success here requires a real connect.
    drop(std::os::unix::net::UnixStream::connect(socket_path)?);
    if matches!(
        disposition,
        EnsureDisposition::Reused | EnsureDisposition::Joined
    ) {
        refuse_another_major(socket_path)?;
    }
    Ok(disposition)
}

/// How long a server that was already there may take to name its version. One
/// that is busy is still there, so silence is no failure.
const VERSION_WAIT: std::time::Duration = std::time::Duration::from_millis(500);

/// A running server this phux can't speak to, in the server's words.
#[derive(Debug)]
struct OtherMajor(String);

impl std::fmt::Display for OtherMajor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for OtherMajor {}

/// Fail when the server that is there speaks another protocol major: every
/// command after this one would be refused.
fn refuse_another_major(socket_path: &Path) -> std::io::Result<()> {
    if cfg!(feature = "line2") && is_line_two(socket_path) {
        return Ok(());
    }
    let hello = async {
        let connect = phux_client::attach::connection::Connection::connect(socket_path);
        tokio::time::timeout(VERSION_WAIT, connect).await
    };
    match super::build_cli_runtime()?.block_on(hello) {
        Ok(Err(phux_client::attach::AttachError::IncompatibleProtocol(message))) => {
            Err(std::io::Error::other(OtherMajor(message)))
        }
        _ => Ok(()),
    }
}

/// Run `phux server` as parsed. `--ensure` returned before tracing, in
/// `crate::run`; `server permissions` needs no server.
pub(crate) fn run(args: crate::commands::ServerArgs, socket: Option<PathBuf>) -> ExitCode {
    let log_level = args.effective_log_level();
    match args.action {
        Some(crate::commands::ServerAction::Permissions { json, open }) => {
            return run_permissions(socket, json.json, open);
        }
        Some(crate::commands::ServerAction::Restart { json }) => {
            return restart::run(socket, json.json);
        }
        #[cfg(feature = "line2")]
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
        #[cfg(not(feature = "line2"))]
        Some(crate::commands::ServerAction::Restore { .. }) => {
            error!("server restore: this phux has no 2.0 server");
            return ExitCode::FAILURE;
        }
        Some(crate::commands::ServerAction::Stop { yes, json }) => {
            return stop::run(socket, yes, json.json);
        }
        None => {}
    }
    #[cfg(feature = "line2")]
    if is_line_two(&socket.clone().unwrap_or_else(default_socket_path)) {
        return two::run(&args, socket);
    }
    let crate::commands::ServerArgs {
        action: _,
        // --ensure returns from run before tracing and this dispatch.
        ensure: _,
        json: _,
        log_level: _,
        session,
        listen,
        quic,
        webtransport,
        connect,
        hub,
        exit_after_idle,
        autosave,
        daemonize,
        seed_command,
        seed_cwd,
        resume,
        no_seed,
    } = args;
    if let Some(addr) = webtransport {
        tracing::warn!("server: WebTransport was removed; ignoring --webtransport {addr}");
    }
    if let Some(addr) = std::env::var_os("PHUX_WT_ADDR") {
        tracing::warn!(
            "server: WebTransport was removed; ignoring PHUX_WT_ADDR={}",
            addr.to_string_lossy()
        );
    }
    // An upgrade re-execs with the old argv; a supervised server takes the
    // listeners its unit names now (`service install --adopt` rewrote it).
    let (listen, quic) = match (resume, &socket) {
        (Some(_), Some(path)) => crate::commands::service::listeners_on_resume(path, listen, quic),
        _ => (listen, quic),
    };
    run_server(
        (!no_seed).then_some(session.as_str()),
        socket,
        listen,
        quic,
        connect,
        hub,
        log_level,
        exit_after_idle.map(crate::commands::duration::DurationArg::secs_ceil),
        autosave.as_deref(),
        daemonize,
        seed_command.as_deref(),
        seed_cwd.as_deref(),
        resume,
    )
}

#[cfg(test)]
mod tests;
