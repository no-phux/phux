use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::attach::AttachError;
use phux_client::kill::ShutdownOutcome;
use phux_config::socket::default_socket_path;

use crate::commands::json_err::{self, codes};
use crate::commands::server_target::ServerTarget;
use crate::commands::{cli_runtime, report_no_server, warn_interleaved_degradation};

/// The refusal of a kill that names nothing.
pub(crate) fn nothing_to_kill() -> json_err::Refusal {
    json_err::Refusal::new(
        codes::USAGE_ERROR,
        "kill needs a target: a session name, a pane like @3, or --server",
        "`phux ls` lists the sessions and panes",
        crate::exit_codes::EXIT_USAGE,
    )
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

    if phux_config::socket::is_line_two(&socket_path) {
        return rt.block_on(async {
            if super::server::two::ask_to_end(&socket_path).await.is_none() {
                error!(
                    "the server at {} was not asked to end",
                    socket_path.display()
                );
                return ExitCode::FAILURE;
            }
            until_gone(&socket_path).await
        });
    }

    rt.block_on(async move {
        let mut conn = match ServerTarget::local(&socket_path).connect().await {
            Ok(conn) => conn,
            Err(err) => return report_no_server(&err, &socket_path, "kill --server"),
        };

        let result = phux_client::kill::shutdown(&mut conn, 1).await;
        drop(conn);
        match result {
            // The server acks then tears down, so losing the connection at
            // any point after the request is the expected shape, not a fault.
            Ok((ShutdownOutcome::Ok, degradation)) => warn_interleaved_degradation(&degradation),
            Err(AttachError::Disconnected) => {}
            Ok((outcome, degradation)) => {
                warn_interleaved_degradation(&degradation);
                error!("{}", crate::replies::shutdown_failure(&outcome));
                return ExitCode::from(2);
            }
            Err(err) => {
                error!("kill --server failed: {err}");
                return ExitCode::FAILURE;
            }
        }

        until_gone(&socket_path).await
    })
}

/// Wait for the socket to stop answering, not merely for the ack: the caller's
/// next act is often to start a replacement, and returning while the old server
/// still holds the socket makes that fail.
pub(crate) async fn until_gone(socket_path: &std::path::Path) -> ExitCode {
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

#[cfg(test)]
mod tests;
