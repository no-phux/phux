//! Auto-spawning a server for a client verb, and handing an older one over.

use std::path::Path;
use std::time::Instant;

use phux_config::socket::{self, SocketState};

use super::run::open_server_log;
use super::{
    AUTO_SPAWN_SOCKET_TIMEOUT, EnsureDisposition, SPAWN_LOCK_TIMEOUT, ensure, socket_poll_interval,
};

/// Environment variable that gives an auto-spawned daemon an idle backstop,
/// in seconds (`1..=86_400`, as `--exit-after-idle`). Public so the
/// integration harness re-arms it by name.
pub const AUTO_SPAWN_IDLE_ENV: &str = "PHUX_AUTO_SPAWN_EXIT_AFTER_IDLE";

/// The upper bound `--exit-after-idle` accepts.
const AUTO_SPAWN_IDLE_MAX_SECS: u64 = 86_400;

/// Resolve the idle limit an auto-spawned daemon should carry, if any.
/// `None` in production: an unattended server stays up; the
/// variable is an opt-in for test harnesses so auto-spawned daemons cannot
/// leak. A malformed value warns (unless `quiet`) and is ignored.
fn auto_spawn_idle_limit(quiet: bool) -> Option<u64> {
    let raw = std::env::var_os(AUTO_SPAWN_IDLE_ENV)?;
    let text = raw.to_string_lossy();
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = parse_auto_spawn_idle(trimmed);
    if parsed.is_none() && !quiet {
        warn!(
            "ignoring {AUTO_SPAWN_IDLE_ENV}={trimmed} \
             (want whole seconds, 1..={AUTO_SPAWN_IDLE_MAX_SECS}); \
             the auto-spawned server will have no idle limit"
        );
    }
    parsed
}

/// The pure half of [`auto_spawn_idle_limit`], matching the flag's range.
pub(super) fn parse_auto_spawn_idle(raw: &str) -> Option<u64> {
    raw.parse::<u64>()
        .ok()
        .filter(|secs| (1..=AUTO_SPAWN_IDLE_MAX_SECS).contains(secs))
}

/// Fork-exec the current binary as a detached `phux server --daemonize`, with
/// stderr on the canonical server log, and wait for it to accept. The child is
/// not kept: it owns its own lifecycle.
pub(crate) fn maybe_auto_spawn_server(
    socket_path: &Path,
    session: Option<&str>,
    seed_command: Option<&str>,
    quiet: bool,
    login_shell: bool,
) -> std::io::Result<()> {
    // On macOS the installed `phux Server.app` runs instead when it holds this
    // build, so privacy grants stay on one stable program.
    let current_exe = phux_config::server_bundle::server_executable(std::env::current_exe()?);
    let log_path = phux_config::instance::server_log_path();

    // The banner names the log; suppressed under `--json`.
    if !quiet {
        info!(
            "starting the phux server at {} (its log: {})",
            socket_path.display(),
            log_path.display()
        );
    }

    // Best-effort: fall back to /dev/null if the log cannot be opened.
    let log = open_server_log(&log_path).ok();
    // Where this daemon's output starts in the shared, append-only log.
    let log_offset = log
        .as_ref()
        .and_then(|file| file.metadata().ok())
        .map(|metadata| metadata.len());

    let mut cmd = std::process::Command::new(current_exe);
    cmd.arg("server")
        .arg("--socket")
        .arg(socket_path)
        .arg("--daemonize")
        // A `switch-host` successor's hand-off markers describe its own
        // terminal; the server and every pane it spawns must not inherit them.
        .env_remove(phux_tui::attach::hosts::ALT_SCREEN_HANDOFF_ENV)
        .env_remove(phux_tui::attach::hosts::VISITS_HANDOFF_ENV)
        .env_remove(crate::commands::bootstrap::UNSEEDED_ENV);
    // A server started from a non-login environment gets the service marker, so
    // its panes run login shells.
    if login_shell {
        cmd.env(crate::commands::service::SERVICE_MANAGED_ENV, "1");
    }
    match session {
        Some(name) => {
            cmd.arg("--session").arg(name);
            // The seed is the session the client named from its cwd; start
            // its shell there too, not in $HOME.
            if let Ok(cwd) = std::env::current_dir() {
                cmd.arg("--seed-cwd").arg(cwd);
            }
        }
        None => {
            cmd.arg("--no-seed");
        }
    }
    if let Some(seed) = seed_command {
        cmd.arg("--seed-command").arg(seed);
    }
    // Passed as a flag so a leaked server shows its bound in `ps`.
    if let Some(secs) = auto_spawn_idle_limit(quiet) {
        cmd.arg("--exit-after-idle").arg(secs.to_string());
    }

    // `--daemonize` only calls `setsid`, so this is the server process itself.
    // It is dropped (not killed) once accepting: it owns its own lifecycle.
    let child = ensure::spawn_daemon(&mut cmd, log)?;

    wait_until(is_up, socket_path, "auto-spawned server", &log_path, || {
        // `try_wait` is a non-blocking `waitpid`: watching the daemon this way
        // cannot change its lifetime, unlike another connect.
        let status = child.try_wait().ok().flatten()?;
        Some(early_exit_error(socket_path, status, &log_path, log_offset))
    })
}

/// The error for a spawned server that exited before accepting: its exit
/// status and the tail of what it wrote to the log (its bind or config error).
fn early_exit_error(
    socket_path: &Path,
    status: std::process::ExitStatus,
    log_path: &Path,
    log_offset: Option<u64>,
) -> std::io::Error {
    let output = log_offset.and_then(|offset| startup_output(log_path, offset));
    if let Some(reason) = output.as_deref().and_then(reported_error) {
        return std::io::Error::other(format!(
            "the server didn't start: {reason} (see {})",
            log_path.display()
        ));
    }
    let output = output.map_or_default(|text| format!(": {}", last_lines(&text)));
    std::io::Error::other(format!(
        "auto-spawned server exited before accepting on {} ({status}){output} (see {})",
        socket_path.display(),
        log_path.display(),
    ))
}

/// The error the server printed for a person (`phux: error: …` and its
/// `hint:` lines) as one line, leaving out the log records around it.
fn reported_error(output: &str) -> Option<String> {
    let mut lines = output.lines().rev().skip_while(|line| {
        !(line.starts_with("phux: error: ") || line.trim_start().starts_with("hint: "))
    });
    let mut hints = Vec::new();
    let error = loop {
        let line = lines.next()?;
        if let Some(error) = line.strip_prefix("phux: error: ") {
            break error;
        }
        hints.push(line.trim_start().strip_prefix("hint: ")?);
    };
    let error = error.strip_prefix("server: ").unwrap_or(error);
    let error = error.strip_prefix("cannot start: ").unwrap_or(error);
    let parts: Vec<&str> = std::iter::once(error)
        .chain(hints.into_iter().rev())
        .collect();
    Some(parts.join("; "))
}

/// The last few non-empty lines of `output`, as one.
fn last_lines(output: &str) -> String {
    /// Enough for the fatal line and its context, not a whole crash dump.
    const MAX_LINES: usize = 3;
    let lines: Vec<&str> = output.lines().map(str::trim).collect();
    lines[lines.len().saturating_sub(MAX_LINES)..].join("; ")
}

/// The non-empty lines a spawned server appended to its log from `offset`.
fn startup_output(log_path: &Path, offset: u64) -> Option<String> {
    use std::io::{Read as _, Seek as _, SeekFrom};
    const MAX_BYTES: u64 = 16 * 1024;
    let mut file = std::fs::File::open(log_path).ok()?;
    let len = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(offset.max(len.saturating_sub(MAX_BYTES))))
        .ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// A service manager or re-exec owns the server; there is no child to watch.
pub(super) fn wait_for_service(socket_path: &Path) -> std::io::Result<()> {
    wait_until(
        socket::accepts,
        socket_path,
        "the supervised server",
        &phux_config::instance::server_log_path(),
        || None,
    )
}

/// Whether the server that was started on `socket_path` is there for whoever
/// comes. One of 2.0 takes its address first and reads its store then, which it
/// may not survive.
pub(super) fn is_up(socket_path: &Path) -> bool {
    #[cfg(feature = "line2")]
    if phux_config::socket::is_line_two(socket_path) {
        // The caller may be in a runtime already.
        let met = || crate::commands::two::is_met(socket_path);
        return std::thread::scope(|scope| scope.spawn(met).join().unwrap_or(true));
    }
    socket::accepts(socket_path)
}

/// Block until the server is there (`is_up`: its socket accepts, and not merely
/// exists), or the auto-spawn deadline passes. `what` names what is being
/// waited on. `exited` reports a server that died before that, which fails the
/// wait at once instead of at the deadline.
fn wait_until(
    is_up: impl Fn(&Path) -> bool,
    socket_path: &Path,
    what: &str,
    log_path: &Path,
    mut exited: impl FnMut() -> Option<std::io::Error>,
) -> std::io::Result<()> {
    let start = Instant::now();
    loop {
        // Accepting, not merely live: a server holding the lock before its
        // bind reads as live, and the caller's connect would then fail.
        if is_up(socket_path) {
            return Ok(());
        }
        if let Some(err) = exited() {
            // A loser of a bind race exits because another server is live.
            if is_up(socket_path) {
                return Ok(());
            }
            return Err(err);
        }
        let elapsed = start.elapsed();
        if elapsed >= AUTO_SPAWN_SOCKET_TIMEOUT {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!(
                    "{what} did not accept on {} within {:?} (see {})",
                    socket_path.display(),
                    AUTO_SPAWN_SOCKET_TIMEOUT,
                    log_path.display(),
                ),
            ));
        }
        std::thread::sleep(socket_poll_interval(elapsed));
    }
}

#[derive(Clone, Copy)]
pub(super) enum Seed<'a> {
    Configured,
    Named(&'a str, Option<&'a str>),
    None,
}

/// Attach already resolved the seed alongside its target and prediction policy.
pub(crate) fn ensure_server(
    socket_path: &Path,
    session: &str,
    seed_command: Option<&str>,
    quiet: bool,
) -> std::io::Result<EnsureDisposition> {
    let seed = Seed::Named(session, seed_command);
    ensure_server_with(socket_path, seed, quiet, false)
}

/// [`ensure_server`] without a seed session (`phux new --empty`, ADR-0105).
pub(crate) fn ensure_server_unseeded(
    socket_path: &Path,
    quiet: bool,
) -> std::io::Result<EnsureDisposition> {
    ensure_server_with(socket_path, Seed::None, quiet, false)
}

/// [`ensure_server_unseeded`] for `phux bootstrap` (`phux attach --ssh`,
/// ADR-0120): a server started here gets the login-shell marker, because ssh
/// ran it non-interactively.
pub(crate) fn ensure_server_for_bootstrap(socket_path: &Path) -> std::io::Result<()> {
    let unseeded = std::env::var_os(crate::commands::bootstrap::UNSEEDED_ENV).is_some();
    let seed = if unseeded {
        Seed::None
    } else {
        Seed::Configured
    };
    ensure_server_with(socket_path, seed, false, true).map(|_| ())
}

/// A live server costs one probe and no seed lookup or spawn lock.
pub(super) fn ensure_server_with(
    socket_path: &Path,
    seed: Seed<'_>,
    quiet: bool,
    login_shell: bool,
) -> std::io::Result<EnsureDisposition> {
    if socket::probe_settled(socket_path) == SocketState::Live {
        // A live socket may be a supervised server login started; retire a
        // leftover `--adopt` marker.
        crate::commands::service::sweep_stale_adoption_marker(socket_path);
        if !quiet {
            reconcile_version_skew(socket_path);
        }
        return Ok(EnsureDisposition::Reused);
    }

    // A slow config read must not hold the spawn lock.
    let configured;
    let (session, seed_command) = match seed {
        Seed::Configured => {
            configured = crate::commands::attach::configured_seed();
            (Some(configured.0.as_str()), configured.1.as_deref())
        }
        Seed::Named(name, command) => (Some(name), command),
        Seed::None => (None, None),
    };

    // Serialise the spawn decision. Failing to lock is not fatal: the server's
    // own bind-time probe still rejects a duplicate.
    let guard = SpawnLock::acquire(&socket::spawn_lock_path(socket_path));

    // Re-probe under the lock: the previous holder likely spawned it.
    if socket::probe_settled(socket_path) == SocketState::Live {
        crate::commands::service::sweep_stale_adoption_marker(socket_path);
        return Ok(EnsureDisposition::Joined);
    }

    // One that was stopped takes its socket away, so this one fell. Its service
    // would start the next only after a while.
    let state = socket::probe(socket_path);
    if state == SocketState::Stale && restarted_by_its_service(socket_path) {
        let result = wait_for_service(socket_path);
        drop(guard);
        return noting_failure(
            socket_path,
            result.map(|()| EnsureDisposition::SupervisedStarted),
        );
    }

    // Nothing is accepting; remove a dead server's socket entry.
    if let Err(err) = socket::reap_stale(socket_path) {
        tracing::warn!(
            path = %socket_path.display(),
            error = %err,
            "could not remove stale socket entry",
        );
    }

    // A pending `--adopt` unit for this socket gets first refusal;
    // an ordinary installed unit does not, so a stopped server stays stopped.
    if matches!(
        crate::commands::service::complete_pending_adoption(socket_path, quiet),
        crate::commands::service::Handover::Started
    ) {
        let result = wait_for_service(socket_path);
        drop(guard);
        return noting_failure(
            socket_path,
            result.map(|()| EnsureDisposition::SupervisedStarted),
        );
    }

    let result = maybe_auto_spawn_server(socket_path, session, seed_command, quiet, login_shell)
        .map(|()| EnsureDisposition::DaemonStarted);
    drop(guard);
    noting_failure(socket_path, result)
}

/// Have the init system start the server of this socket, if that is its own.
fn restarted_by_its_service(socket_path: &Path) -> bool {
    use crate::commands::service::supervision::{restart_command, run_restart_command, tends};

    let Some(supervision) = tends(socket_path) else {
        return false;
    };
    restart_command(supervision).is_some_and(|command| {
        run_restart_command(command)
            .inspect_err(|why| warn!("its service did not start again: {why}"))
            .is_ok()
    })
}

/// Park a failed start for the verb's later JSON `no_server` error, which
/// otherwise knows only that nothing answered (`error.auto_start_error`).
fn noting_failure(
    socket_path: &Path,
    result: std::io::Result<EnsureDisposition>,
) -> std::io::Result<EnsureDisposition> {
    if let Err(err) = &result {
        crate::commands::json_err::record_auto_start_failure(socket_path, err);
    }
    result
}

/// Never downgrade on attach or bounce between different next commits of
/// one package. An explicit install or `phux upgrade` can switch builds.
/// Keep the legacy handoff rule for unversioned development binaries.
pub(super) fn server_is_older(theirs: &str, ours: &str) -> bool {
    use crate::commands::version::package;
    if theirs == ours {
        return false;
    }
    match (package(theirs), package(ours)) {
        (Some(theirs), Some(ours)) => theirs < ours,
        _ => true,
    }
}

/// Hand a server running an older build over to this one in place
/// (ADR-0032 re-exec, panes survive), for binaries replaced by a package
/// manager. A newer server is left alone. Best-effort: on refusal the old
/// server keeps running.
fn reconcile_version_skew(socket_path: &Path) {
    let ours = env!("PHUX_VERSION_LABEL");
    let Some(theirs) = phux_server::health::running_version() else {
        return;
    };
    if !server_is_older(&theirs, ours) {
        if theirs != ours {
            tracing::debug!(
                theirs,
                ours,
                "running server is not older; leaving it in place"
            );
        }
        return;
    }

    let result = crate::commands::upgrade::request_upgrade(socket_path);
    let pid = result.as_ref().err().and_then(|err| {
        phux_client::attach::is_incompatible_protocol(err)
            .then(|| crate::commands::diagnostics::server_pid(socket_path))
            .flatten()
    });
    let lines = skew_handover_lines(&theirs, ours, &result, socket_path, pid);
    // "Upgrading it in place" only after the server has accepted the hand-over.
    // An incompatible refusal says which side to update instead.
    let started = matches!(result, Ok(crate::commands::upgrade::UpgradeAck::Upgrading));
    for line in &lines {
        if started {
            info!("{line}");
        } else {
            warn!("{line}");
        }
    }
    if started {
        // Wait for the re-exec'd server so the caller's connect does not race it.
        let _ = wait_for_service(socket_path);
    }
}

/// What auto-attach tells the user about a version skew hand-over.
pub(super) fn skew_handover_lines(
    theirs: &str,
    ours: &str,
    result: &Result<crate::commands::upgrade::UpgradeAck, phux_client::attach::AttachError>,
    socket: &Path,
    pid: Option<i32>,
) -> Vec<String> {
    use crate::commands::upgrade::UpgradeAck;
    use phux_client::attach::AttachError;
    match result {
        Ok(UpgradeAck::Upgrading) => vec![format!(
            "the running server is {theirs}, this binary is {ours} — upgrading it in place"
        )],
        Ok(UpgradeAck::Refused(message) | UpgradeAck::Unexpected(message)) => vec![format!(
            "the server declined the upgrade ({message}); continuing on {theirs}"
        )],
        Err(AttachError::IncompatibleProtocol(message)) => {
            phux_client::explain::other_version_lines(socket, message, pid)
        }
        Err(err) => vec![format!(
            "could not upgrade the running server ({err}); continuing on {theirs}"
        )],
    }
}

/// An advisory `flock` held for the duration of a spawn decision, scoped to
/// the profile's runtime dir. The lock file is never unlinked (a new inode
/// would not exclude holders of the old one).
pub(super) struct SpawnLock(std::fs::File);

impl SpawnLock {
    /// Take the lock, waiting up to [`SPAWN_LOCK_TIMEOUT`]; unlocked on failure.
    pub(super) fn acquire(path: &Path) -> Option<Self> {
        use std::os::unix::fs::DirBuilderExt as _;

        // Private from the start: the server refuses a socket directory that
        // a umask of 002 left group-writable.
        std::fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(path.parent()?)
            .ok()?;
        let file = rustix::fs::open(
            path,
            rustix::fs::OFlags::CREATE
                | rustix::fs::OFlags::WRONLY
                | rustix::fs::OFlags::CLOEXEC
                | rustix::fs::OFlags::NOFOLLOW
                | rustix::fs::OFlags::NONBLOCK,
            rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR,
        )
        .ok()?;
        let file = std::fs::File::from(file);
        if !file.metadata().ok()?.is_file() {
            return None;
        }
        // The holder releases this lock as soon as its socket accepts.
        let start = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Some(Self(file)),
                Err(std::fs::TryLockError::WouldBlock) if start.elapsed() < SPAWN_LOCK_TIMEOUT => {
                    std::thread::sleep(socket_poll_interval(start.elapsed()));
                }
                Err(_) => return None,
            }
        }
    }
}

impl Drop for SpawnLock {
    fn drop(&mut self) {
        // Best-effort: closing the descriptor releases the lock anyway.
        let _ = self.0.unlock();
    }
}

include!("spawn/recovery_tests.rs");
