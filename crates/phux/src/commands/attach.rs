use std::io::{self, IsTerminal};
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use phux_config::socket::default_socket_path;

use crate::commands::rec::RecordSpec;

/// Refuse interactive entry points before they can start a server, connect,
/// or make a session that nobody is shown.
pub(crate) fn interactive_tty_preflight() -> Result<(), ExitCode> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        error!("phux needs a terminal to attach, and stdin or stdout isn't one");
        hint!(
            "from a script, create a session with `phux new -s NAME --json` and drive it with \
             `phux send-keys` and `phux snapshot`."
        );
        return Err(ExitCode::FAILURE);
    }
    if !blood::is_here() {
        error!("this phux was built without its terminal UI, so it can't attach");
        hint!(
            "`phux channel blood` installs one that has it; in a checkout, `just blood-tui attach` \
             builds it, and {}=PATH names one",
            blood::CLIENT_ENV
        );
        return Err(ExitCode::FAILURE);
    }
    Ok(())
}

/// How long the look before the terminal waits for the server.
const MISSING_SESSION_PROBE: Duration = Duration::from_secs(2);

/// `phux attach NAME` without a terminal: when the server here has no `NAME`,
/// that is the mistake to report, ahead of the terminal. Starts no server.
pub(crate) fn missing_session_without_tty(
    args: &crate::commands::AttachArgs,
    socket: Option<&Path>,
) -> Option<ExitCode> {
    if io::stdin().is_terminal() && io::stdout().is_terminal() {
        return None;
    }
    let name = args.session.as_deref()?;
    let is_dialed = args.quic.is_some() || args.ws.is_some() || args.ssh.is_some();
    if is_dialed || args.remote.is_some() || socket.is_none() && far::is_elsewhere(name) {
        return None;
    }
    let socket = socket.map_or_else(default_socket_path, Path::to_owned);
    let runtime = crate::commands::build_cli_runtime().ok()?;
    let look = async {
        let look = crate::commands::two::names(name, &socket);
        tokio::time::timeout(MISSING_SESSION_PROBE, look).await
    };
    let is_there = runtime.block_on(look).ok()?.ok()?;
    (!is_there).then(|| crate::commands::two::no_session(name).emit(false))
}

/// Export the `--rec` capture and report it, once the TUI is down. Runs even
/// when the attach ended badly: the bytes up to the failure are playable.
pub(crate) fn finalize_recording(rec: Option<&RecordSpec>) {
    if let Some(spec) = rec {
        crate::commands::rec::finalize(spec);
    }
}

pub(crate) mod asks;
mod blood;
mod bridge;
pub(crate) mod far;
mod home;
pub(crate) mod host_pipe;
mod local;
mod lost;
pub(crate) mod native;
pub(crate) mod remote;
mod stdio;
pub(crate) use blood::attach;
pub(crate) use home::{configured_seed, configured_session_name_template};
pub(crate) use stdio::run_attach_stdio;

#[cfg(test)]
mod tests;
