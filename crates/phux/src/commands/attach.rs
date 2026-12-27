use std::io::{self, IsTerminal};
use std::path::Path;
use std::process::ExitCode;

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

/// The override for [`nested_attach_guard`]: set non-empty to attach a TUI to
/// the server whose pane it is running in anyway.
pub(crate) const ALLOW_NESTED_ENV: &str = "PHUX_ALLOW_NESTED";

/// Refuse to attach an interactive client to the very server whose pane this
/// process is running in. That client would render itself inside itself:
/// every frame it draws is pane output it then has to draw again. A pane
/// carries `PHUX_TERMINAL_ID` and `PHUX_SOCKET` (set at spawn); attaching to
/// another server, a registered host, or a QUIC endpoint never trips this.
pub(crate) fn nested_attach_guard(socket_path: &Path) -> Result<(), ExitCode> {
    let env = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    if !is_nested_attach(
        socket_path,
        env("PHUX_TERMINAL_ID").is_some(),
        env("PHUX_SOCKET").as_deref().map(Path::new),
        env(ALLOW_NESTED_ENV).is_some(),
    ) {
        return Ok(());
    }
    error!(
        "refusing to attach from inside one of this server's own panes \
         (the client would draw itself inside itself)."
    );
    hint!(
        "Switch sessions with the session picker (`C-a s`), or set \
         {ALLOW_NESTED_ENV}=1 if nesting is intentional."
    );
    Err(ExitCode::from(2))
}

/// [`nested_attach_guard`]'s decision with the environment injected.
fn is_nested_attach(
    socket_path: &Path,
    in_pane: bool,
    pane_socket: Option<&Path>,
    allow_nested: bool,
) -> bool {
    if !in_pane || allow_nested {
        return false;
    }
    let Some(pane_socket) = pane_socket else {
        return false;
    };
    let canonical = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    canonical(pane_socket) == canonical(socket_path)
}

/// Export the `--rec` capture and report it, once the TUI is down. Runs even
/// when the attach ended badly: the bytes up to the failure are playable.
pub(crate) fn finalize_recording(rec: Option<&RecordSpec>) {
    if let Some(spec) = rec {
        crate::commands::rec::finalize(spec);
    }
}

/// The client's cwd as a wire `cwd`, so a seed pane starts in the user's
/// project directory rather than the daemon's. `None` only when unreadable; the
/// server validates it and falls back to its default.
pub(crate) fn client_cwd() -> Option<String> {
    std::env::current_dir()
        .ok()
        .map(|path| path.to_string_lossy().into_owned())
}

/// One config snapshot per attach; an unreadable file is not a missing one.
pub(super) type AttachConfig = Result<phux_config::Config, phux_config::ConfigError>;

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
#[cfg(test)]
use local::{missing_session_lines, session_is_missing};
pub(crate) use local::{
    missing_session_without_tty, run_attach, run_attach_rec, session_of_target,
};
pub(crate) use remote::{Repair, run_attach_remote, run_attach_remote_outcome};
pub(crate) use stdio::run_attach_stdio;

#[cfg(test)]
mod tests;
