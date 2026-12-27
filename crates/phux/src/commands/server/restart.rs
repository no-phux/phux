//! `phux server restart`: stop the server, start it again through the
//! service unit when one supervises it, and relaunch the panes the stop
//! ended.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::Duration;

use phux_config::loader as config_loader;
use phux_config::socket::{default_socket_path, probe_settled};

use crate::commands::service::supervision::{
    UnitCommand, restart_command, run_restart_command, start_command, supervision,
};
use crate::commands::update::progress::{TerminalProgress, paint};

/// How long a unit start runs before a person at a terminal is told what it
/// is waiting on.
const QUIET: Duration = Duration::from_secs(2);

/// See the module docs. With `[restore] on-start` (the default) the new
/// server relaunches the panes itself, and a `phux restore` here would race
/// it; without, this runs one.
pub(crate) fn run(socket: Option<PathBuf>, json: bool) -> ExitCode {
    let socket_path = socket.unwrap_or_else(default_socket_path);
    let two = phux_config::socket::is_line_two(&socket_path);
    let server_restores =
        two || config_loader::load().map_or(true, |config| config.restore.on_start);
    if !server_restores {
        return match restart(&socket_path, json) {
            Ok(()) => {
                crate::commands::org::run_restore(None, false, false, json, Some(socket_path))
            }
            Err(code) => code,
        };
    }
    crate::output::prose_as_json(json, "server restart", || {
        match restart(&socket_path, json) {
            Ok(()) => {
                outln!("server restarted; {}", starts_again(two));
                ExitCode::SUCCESS
            }
            Err(code) => code,
        }
    })
}

/// What the new server starts again.
const fn starts_again(two: bool) -> &'static str {
    if two {
        "shells start again, and a command does when you say so (`restore.on-start`)"
    } else {
        "it relaunches the panes the stop ended (`restore.on-start`)"
    }
}

/// Stop the server with `phux kill --server`'s clean exit, which a launchd
/// or systemd unit does not restart by itself, then start it: through the
/// unit when one supervises it, so it keeps the unit's arguments (`--hub`,
/// listeners), else the way any `phux` command would.
fn restart(socket_path: &Path, json: bool) -> Result<(), ExitCode> {
    let unit = restart_command(supervision(socket_path));
    announce(socket_path);
    let stopped = crate::commands::kill::run_kill_server(Some(socket_path.to_path_buf()));
    if stopped != ExitCode::SUCCESS {
        return Err(stopped);
    }
    start_through(unit, socket_path, json).map_err(|err| {
        error!("server restart: {}: {err}", socket_path.display());
        ExitCode::FAILURE
    })
}

/// `phux service start`: the start of a [`restart`], where no server runs.
pub(crate) fn start(socket: Option<PathBuf>) -> ExitCode {
    let socket_path = socket.unwrap_or_else(default_socket_path);
    let (done, what) = if probe_settled(&socket_path).needs_server() {
        let unit = start_command(supervision(&socket_path));
        (
            start_through(unit, &socket_path, false),
            "started the server",
        )
    } else {
        // It may not accept yet, or be too busy to.
        (
            super::spawn::wait_for_service(&socket_path),
            "a server runs",
        )
    };
    match done {
        Ok(()) => {
            outln!("phux: {what} at {}", socket_path.display());
            ExitCode::SUCCESS
        }
        Err(err) => {
            error!("service start: {}: {err}", socket_path.display());
            ExitCode::FAILURE
        }
    }
}

/// Through `unit`, else the way any `phux` command starts one.
fn start_through(unit: Option<UnitCommand>, socket_path: &Path, json: bool) -> std::io::Result<()> {
    match unit {
        Some(command) => {
            // launchd holds back a job started in the last minute or so;
            // `kickstart` waits that out before it returns.
            info!("starting the service unit with {}", command.0);
            let line = waiting_line(command.0, TerminalProgress::wanted(json));
            with_waiting_line(line, || {
                run_restart_command(command)
                    .map_err(std::io::Error::other)
                    .and_then(|()| super::spawn::wait_for_service(socket_path))
            })
        }
        // Unseeded: the sessions survive in the server's store, and a seed
        // would add one named after wherever this ran.
        None => super::ensure_accepting(socket_path, false).map(drop),
    }
}

/// The Global key a restart rings before the stop. An attached client that
/// hears it waits for the server; any other shutdown ends its attach.
const RESTART_KEY: &str = "phux.server.restart/v1";

/// How long the restart waits for the server to have passed the ring on.
const ANNOUNCE_WAIT: Duration = Duration::from_secs(2);

/// Tell attached clients that the server comes back. A server that cannot
/// pass it on is restarted all the same.
fn announce(socket_path: &Path) {
    use phux_client::attach::connection::Connection;
    use phux_protocol::wire::frame::{FrameKind, Scope};

    let ring = async {
        #[cfg(feature = "line2")]
        if phux_config::socket::is_line_two(socket_path) {
            return super::two::comes_back(socket_path).await;
        }
        let mut conn = Connection::connect(socket_path).await.ok()?;
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        conn.send(&FrameKind::SetMetadata {
            request_id: 1,
            scope: Scope::Global,
            key: RESTART_KEY.to_owned(),
            value: at.map_or(0, |d| d.as_nanos()).to_string().into_bytes(),
        })
        .await
        .ok()?;
        // The set has no reply; a read after it says that it was taken.
        conn.request_metadata(2, Scope::Global, RESTART_KEY.to_owned())
            .await
            .ok()
            .map(drop)
    };
    if let Ok(runtime) = crate::commands::cli_runtime() {
        let _ = runtime.block_on(async { tokio::time::timeout(ANNOUNCE_WAIT, ring).await });
    }
}

/// The line shown while `program` brings the unit back, or `None` when no
/// one is watching: `--json` or a stderr that is not a terminal.
fn waiting_line(program: &str, wanted: bool) -> Option<&'static str> {
    wanted.then_some(match program {
        "launchctl" => "waiting for launchd to start the server...",
        _ => "waiting for systemd to start the server...",
    })
}

/// Run `start`, painting `line` on stderr once it has taken [`QUIET`] and
/// clearing it when `start` returns.
fn with_waiting_line<T>(line: Option<&'static str>, start: impl FnOnce() -> T) -> T {
    let Some(line) = line else {
        return start();
    };
    let (done, finished) = mpsc::channel::<()>();
    let painter = std::thread::spawn(move || {
        if finished.recv_timeout(QUIET) == Err(mpsc::RecvTimeoutError::Timeout) {
            paint(line);
            let _ = finished.recv();
            paint("");
        }
    });
    let started = start();
    drop(done);
    let _ = painter.join();
    started
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `--json` and pipes never carry the line; a terminal names the init
    /// system it waits on.
    #[test]
    fn the_waiting_line_shows_only_to_a_person_and_names_the_init_system() {
        assert_eq!(waiting_line("launchctl", false), None);
        assert_eq!(waiting_line("systemctl", false), None);
        assert_eq!(
            waiting_line("launchctl", true),
            Some("waiting for launchd to start the server...")
        );
        assert_eq!(
            waiting_line("systemctl", true),
            Some("waiting for systemd to start the server...")
        );
    }
}
