//! `phux server restart`: stop the server, start it again through the
//! service unit when one supervises it, and relaunch the panes the stop
//! ended.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_config::loader as config_loader;
use phux_config::socket::default_socket_path;

use crate::commands::service::supervision::{restart_command, run_restart_command, supervision};

/// See the module docs. With `[restore] on-start` (the default) the new
/// server relaunches the panes itself, and a `phux restore` here would race
/// it; without, this runs one.
pub(crate) fn run(socket: Option<PathBuf>, json: bool) -> ExitCode {
    let socket_path = socket.unwrap_or_else(default_socket_path);
    let server_restores = config_loader::load().map_or(true, |config| config.restore.on_start);
    if !server_restores {
        return match restart(&socket_path) {
            Ok(()) => {
                crate::commands::org::run_restore(None, false, false, json, Some(socket_path))
            }
            Err(code) => code,
        };
    }
    crate::output::prose_as_json(json, "server restart", || match restart(&socket_path) {
        Ok(()) => {
            outln!("server restarted; it relaunches the panes the stop ended (`restore.on-start`)");
            ExitCode::SUCCESS
        }
        Err(code) => code,
    })
}

/// Stop the server with `phux kill --server`'s clean exit, which a launchd
/// or systemd unit does not restart by itself, then start it: through the
/// unit when one supervises it, so it keeps the unit's arguments (`--hub`,
/// listeners), else the way any `phux` command would.
fn restart(socket_path: &Path) -> Result<(), ExitCode> {
    let unit = restart_command(supervision(socket_path));
    let stopped = crate::commands::kill::run_kill_server(Some(socket_path.to_path_buf()));
    if stopped != ExitCode::SUCCESS {
        return Err(stopped);
    }
    let started = match unit {
        Some(command) => {
            // launchd holds back a job started in the last minute or so;
            // `kickstart` waits that out before it returns.
            info!("starting the service unit with {}", command.0);
            run_restart_command(command)
                .map_err(std::io::Error::other)
                .and_then(|()| {
                    super::spawn::wait_until_accepting(
                        socket_path,
                        "the supervised server",
                        &phux_config::instance::server_log_path(),
                        // The init system owns this process; there is no child to watch.
                        || None,
                    )
                })
        }
        // Unseeded: the sessions survive in the server's store, and a seed
        // would add one named after wherever this ran.
        None => super::ensure_accepting(socket_path, false).map(drop),
    };
    started.map_err(|err| {
        error!("server restart: {}: {err}", socket_path.display());
        ExitCode::FAILURE
    })
}
