use std::path::PathBuf;
use std::process::ExitCode;

use phux_config::socket::default_socket_path;

use crate::commands::cli_runtime;
use crate::commands::json_err::{self, codes};

/// The refusal of a kill that names nothing.
pub(crate) fn nothing_to_kill() -> json_err::Refusal {
    json_err::Refusal::new(
        codes::USAGE_ERROR,
        "kill needs a target: a session name, a pane like @3, or --server",
        "`phux ls` lists the sessions and panes",
        crate::exit_codes::EXIT_USAGE,
    )
}

/// `phux kill --server`. The server ends when it is told so on its own socket
/// alone, so nothing is dialed for one elsewhere (`is_far`).
pub(crate) fn kill_server(is_far: bool, socket: Option<PathBuf>) -> ExitCode {
    if !is_far {
        return run_kill_server(socket);
    }
    json_err::Refusal::new(
        codes::USAGE_ERROR,
        "`kill --server` is local-socket only: no server is ended from another computer",
        "`ssh HOST phux kill --server` ends it there; `phux kill --remote HOST NAME` ends a session",
        crate::exit_codes::EXIT_USAGE,
    )
    .emit(crate::json_output_requested())
}

/// `phux kill --server` — stop the running server, ending every session.
/// A `SHUTDOWN` wire command rather than a signal, so the server exits 0 and
/// launchd's `KeepAlive{SuccessfulExit: false}` leaves it stopped.
/// Exit 0 when stopped or already gone (idempotent), 1 when unreachable, 2 when
/// refused.
pub(crate) fn run_kill_server(socket: Option<PathBuf>) -> ExitCode {
    let socket_path = socket.unwrap_or_else(default_socket_path);
    let rt = match cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return code,
    };

    if let Some(what) = phux_config::socket::not_a_socket(&socket_path) {
        error!("{what}; {}", phux_config::socket::ANOTHER_PATH);
        return ExitCode::FAILURE;
    }

    // Nothing listening is success, not an error: the caller asked for the
    // server to be stopped, and it is. Reap a stale entry on the way past so
    // the next auto-spawn does not have to.
    match phux_config::socket::probe(&socket_path) {
        phux_config::socket::SocketState::Absent => {
            info!("no server running at {}", socket_path.display());
            return ExitCode::SUCCESS;
        }
        phux_config::socket::SocketState::Stale => {
            let _ = phux_config::socket::reap_stale(&socket_path);
            info!(
                "no server running at {} (reaped a stale socket)",
                socket_path.display()
            );
            return ExitCode::SUCCESS;
        }
        phux_config::socket::SocketState::Live => {}
    }

    rt.block_on(async {
        if let Err(why) = super::server::serve::ask_to_end(&socket_path).await {
            return why.emit(crate::json_output_requested());
        }
        until_gone(&socket_path).await
    })
}

/// Wait for the socket to stop answering, not merely for the ack: the caller's
/// next act is often to start a replacement, and returning while the old server
/// still holds the socket makes that fail.
async fn until_gone(socket_path: &std::path::Path) -> ExitCode {
    let start = std::time::Instant::now();
    while start.elapsed() < SHUTDOWN_DEADLINE {
        if phux_config::socket::probe(socket_path) != phux_config::socket::SocketState::Live {
            let _ = phux_config::socket::reap_stale(socket_path);
            ok!("server stopped");
            return ExitCode::SUCCESS;
        }
        tokio::time::sleep(super::server::socket_poll_interval(start.elapsed())).await;
    }
    error!(
        "the server was asked to end but is still listening on {} after {}s",
        socket_path.display(),
        SHUTDOWN_DEADLINE.as_secs()
    );
    ExitCode::FAILURE
}

/// How long `--server` waits for the socket to stop answering after the ack;
/// teardown reaps every pane, and a replacement needs the socket free.
const SHUTDOWN_DEADLINE: std::time::Duration = std::time::Duration::from_secs(10);

/// Version of the `kill --json` document. Additive fields do not bump it.
pub(crate) const KILL_SCHEMA_VERSION: u8 = 1;
