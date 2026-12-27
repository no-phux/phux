//! `phux server`: configure, start, and supervise the foreground server.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_config::loader as config_loader;
use phux_config::socket::default_socket_path;

use crate::print_banner;

mod config;
mod listeners;
pub(super) mod machine_policy;

/// The fatal message for a config that exists but fails to load, shared by
/// stderr and the log.
pub(super) fn broken_config_message(path: &Path, err: &impl std::fmt::Display) -> String {
    let path = path.display().to_string();
    let err = err.to_string();
    // Most config errors open with the path the first line already names.
    let detail = err
        .strip_prefix(&path)
        .and_then(|rest| rest.strip_prefix(": "))
        .unwrap_or(&err);
    format!(
        "server: cannot start: config at {path} failed to load\n  {detail}\nrun `phux config check`"
    )
}

/// Log the startup line (pid, version, socket) that attributes what follows
/// in the shared server log, and record the start for crash-loop detection.
pub(super) fn log_startup(socket_path: &Path) {
    let pid = std::process::id();
    tracing::info!(
        pid,
        version = %env!("PHUX_VERSION_LABEL"),
        socket = %socket_path.display(),
        "phux server started",
    );
    phux_server::health::record_start(pid, env!("PHUX_VERSION_LABEL"));
    // A unit file's typo is otherwise silent: nobody watches a daemon's stderr.
    let unknown = crate::environment::reserved::unknown();
    if let Some(message) = crate::environment::reserved::report(&unknown) {
        tracing::warn!("{message}");
    }
    if let Some(note) = phux_config::instance::foreign_state_note() {
        tracing::warn!("{note}");
    }
}

pub(super) fn select_connectors(
    configured: Vec<phux_config::ConnectorConfigEntry>,
    connect: Option<&str>,
) -> Vec<phux_config::ConnectorConfigEntry> {
    match connect {
        Some(relay) => vec![
            configured
                .into_iter()
                .find(|entry| entry.relay == relay)
                .unwrap_or_else(|| phux_config::ConnectorConfigEntry {
                    relay: relay.to_owned(),
                    token_file: None,
                    cert_fingerprint: None,
                }),
        ],
        None => configured,
    }
}

/// Arm the process-wide server concerns and resolve the socket path, or
/// report why the server refuses to start, before any config or runtime work.
pub(super) fn prepare_process(
    socket: Option<PathBuf>,
    daemonize: bool,
    resume: Option<std::os::fd::RawFd>,
) -> Result<PathBuf, ExitCode> {
    // Durable crash capture for this long-running, often detached process.
    phux_server::telemetry::install_server_panic_hook();
    // `PHUX_DEV=1` turns on heap accounting from the first allocation.
    if phux_perf::dev::init_from_env() {
        tracing::info!(
            alloc_installed = phux_perf::alloc::installed(),
            "dev mode on ({}): heap accounting enabled",
            phux_perf::dev::ENV
        );
    }

    // Panes cost descriptors; a launchd-started server inherits a soft limit
    // of 256, which a few dozen panes exhaust.
    if let Some(limit) = phux_server::daemon::raise_descriptor_limit() {
        tracing::debug!(limit, "raised the open-descriptor soft limit");
    }
    // The handoff descriptors arrive with `FD_CLOEXEC` cleared (that is how
    // they survived the exec). Mark everything close-on-exec again so the
    // next upgrade carries only what it clears itself; otherwise every
    // adopted PTY master outlives each later exec as an unowned descriptor.
    if resume.is_some() {
        phux_server::daemon::withhold_inherited_descriptors();
    }

    // Agents in panes run `phux`; make sure one resolves.
    phux_server::daemon::expose_own_cli();

    let socket_path = socket.unwrap_or_else(default_socket_path);
    // Fail before the banner when the path cannot fit in a `sockaddr_un`.
    crate::commands::ensure_socket_path_fits(&socket_path)?;

    // Banner only for a hand-started foreground server.
    if !daemonize && resume.is_none() {
        print_banner();
    }

    // Auto-spawn: detach from the launching terminal so closing it cannot
    // SIGHUP the server. `EPERM` (already a group leader) is harmless.
    if daemonize {
        let _ = rustix::process::setsid();
    }

    Ok(socket_path)
}

/// Load the one config snapshot every consumer binds from, so an edit
/// mid-startup cannot yield a torn read. A missing file yields defaults; a file
/// that fails to load is fatal, because silently dropping hooks and policy
/// behind a normal banner is worse than refusing to start.
pub(super) fn load_config() -> Result<phux_config::Config, ExitCode> {
    crate::commands::config::bundled::with_builtins(load_config_once()?, load_config_once)
        .inspect(phux_server::telemetry::configure_resync_logs)
        .inspect(phux_server::configure_block_model)
}

fn load_config_once() -> Result<phux_config::Config, ExitCode> {
    config_loader::load().map_err(|err| {
        let msg = broken_config_message(&config_loader::config_path(), &err);
        crate::output::error_block(msg.lines());
        tracing::error!(
            path = %config_loader::config_path().display(),
            error = %err,
            "refusing to start: config failed to load; run: phux config check"
        );
        ExitCode::FAILURE
    })
}

/// Report how the runtime stopped and map it to the process exit code.
pub(super) fn report_shutdown<E: std::fmt::Display>(result: Result<(), E>) -> ExitCode {
    match result {
        Ok(()) => {
            info!("server: shutting down cleanly");
            ExitCode::SUCCESS
        }
        Err(err) => {
            error!("server failed: {err}");
            ExitCode::FAILURE
        }
    }
}

mod run_share_cfg;

/// Open the server log for appending: parent dir `0o700`, file `0o600`.
pub(super) fn open_server_log(path: &Path) -> std::io::Result<std::fs::File> {
    if let Some(parent) = path.parent() {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            builder.mode(0o700);
        }
        builder.create(parent)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path)
}

#[path = "share_stamp.rs"]
mod share_stamp;

#[cfg(test)]
#[path = "run_share.rs"]
mod share_config_tests;

#[cfg(test)]
mod tests;
