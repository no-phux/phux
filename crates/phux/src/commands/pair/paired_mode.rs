//! Turning paired mode on when `phux pair` finds no remote listener bound:
//! the one question, the config write and restart, and each refusal. Only an
//! unset `[policy] mode` with a private network address to bind may change
//! anything.

use std::io::{BufRead, Write as _};
use std::path::Path;

use phux_protocol::wire::ListenerDisabledReason;

use super::live::query_live_listeners;
use super::{ListenerQueryError, LiveListeners, NO_BOUND_LISTENER, rebind_server};

/// The words of the refusal when paired mode would bind nothing because
/// this computer has no private network address. Rune recognizes them to
/// show its Tailscale guidance, so they are a contract with that caller.
const NO_PRIVATE_ADDRESS: &str = "no private network address";

/// The one question a terminal gets when nothing is bound because
/// `[policy] mode` is unset. Default is no.
pub(super) const PAIRED_MODE_PROMPT: &str = "phones need paired mode: the server will listen on your tailnet for enrolled devices only. turn it on and restart the server? (panes are kept) [y/N] ";

/// Write `[policy] mode = "paired"` into `config`, creating the file and
/// the `[policy]` table when they are missing. Existing keys and comments
/// stay (`phux_config::settings::write_edit`).
pub(crate) fn write_paired_mode(config: &Path) -> Result<(), String> {
    phux_config::settings::write_edit(
        config,
        "policy.mode",
        phux_config::settings::Edit::Set(toml::Value::String("paired".to_owned())),
    )
    .map_err(|err| format!("could not set [policy] mode in {}: {err}", config.display()))?;
    // A paired server refuses to start on a state directory others can write.
    let state = phux_config::instance::state_dir();
    phux_server::owner_dir::tighten(&state)
        .map_err(|err| format!("could not make {} owner-only: {err}", state.display()))
}

/// Where the paired-mode question is asked. Production reads the terminal;
/// tests inject the answer and record whether a prompt happened.
pub(super) trait ModePrompt {
    /// Whether stdin is a terminal, so a question has someone to answer it.
    fn is_interactive(&self) -> bool;
    /// Show [`PAIRED_MODE_PROMPT`]. Called only when [`Self::is_interactive`].
    fn prompt(&mut self);
    /// One line from the person, without a trailing requirement. `None` at EOF.
    fn read_answer(&mut self) -> Option<String>;
}

/// The terminal [`ModePrompt`].
pub(super) struct StdinModePrompt;

impl ModePrompt for StdinModePrompt {
    fn is_interactive(&self) -> bool {
        std::io::IsTerminal::is_terminal(&std::io::stdin())
    }

    fn prompt(&mut self) {
        eprint!("phux: {PAIRED_MODE_PROMPT}");
        let _ = std::io::stderr().flush();
    }

    fn read_answer(&mut self) -> Option<String> {
        let stdin = std::io::stdin();
        let mut line = String::new();
        let read = stdin.lock().read_line(&mut line).ok()?;
        (read > 0).then_some(line)
    }
}

/// The config and the running server `phux pair` changes when turning
/// paired mode on. Tests substitute both.
pub(super) trait ListenerSetup {
    /// The listeners bound right now.
    fn query(&mut self) -> Result<LiveListeners, ListenerQueryError>;
    /// `[policy] mode` in the user's config. `Ok(None)` is unset.
    fn policy_mode(&mut self) -> Result<Option<phux_config::PolicyMode>, String>;
    /// Whether this computer has an overlay address paired mode would bind.
    fn has_private_address(&mut self) -> bool;
    /// Write `[policy] mode = "paired"`, preserving the rest of the file.
    fn write_paired(&mut self) -> Result<(), String>;
    /// Restart the server in place so the new mode binds a listener.
    fn rebind(&mut self) -> Result<(), String>;
}

/// The real config file and the server on `socket`.
pub(super) struct LiveListenerSetup<'a> {
    /// Server to ask and to restart.
    socket: &'a Path,
}

impl ListenerSetup for LiveListenerSetup<'_> {
    fn query(&mut self) -> Result<LiveListeners, ListenerQueryError> {
        query_live_listeners(self.socket)
    }

    fn policy_mode(&mut self) -> Result<Option<phux_config::PolicyMode>, String> {
        let path = phux_config::loader::config_path();
        phux_config::loader::load_from(&path)
            .map(|config| config.policy.mode)
            .map_err(|err| format!("{}: {err}", path.display()))
    }

    fn has_private_address(&mut self) -> bool {
        !phux_config::overlay::detect().is_empty()
    }

    fn write_paired(&mut self) -> Result<(), String> {
        let path = phux_config::loader::config_path();
        write_paired_mode(&path)?;
        info!(
            "pair: set [policy] mode = \"paired\" in {}; restarting the server (panes are kept)",
            path.display()
        );
        Ok(())
    }

    fn rebind(&mut self) -> Result<(), String> {
        rebind_server(self.socket).map_err(|err| {
            format!(
                "{err}; [policy] mode = \"paired\" is already in config.toml, so `phux upgrade` \
                 binds a listener with panes intact"
            )
        })
    }
}

/// `y` or `yes`, the same answers the other confirmation prompts take.
pub(super) fn is_affirmative(reply: &str) -> bool {
    matches!(reply.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// Whether to write paired mode: `--enable`, or a yes at the one prompt.
/// `--json` is machine output, so it never asks, the same as a run with
/// no terminal. `--enable` still writes.
pub(super) fn accept_paired_mode(enable: bool, json: bool, prompt: &mut dyn ModePrompt) -> bool {
    if enable {
        return true;
    }
    if json || !prompt.is_interactive() {
        return false;
    }
    prompt.prompt();
    prompt
        .read_answer()
        .is_some_and(|line| is_affirmative(&line))
}

/// One line when nothing is bound because `[policy] mode` is unset.
pub(super) fn mode_unset_refusal(socket: &Path) -> String {
    format!(
        "the server at {} {NO_BOUND_LISTENER} because [policy] mode is unset, so none was \
         minted; run `phux pair --enable` or set `[policy] mode = \"paired\"` (`phux doctor`)",
        socket.display()
    )
}

/// One line when paired mode would bind nothing: no overlay address.
pub(super) fn no_private_address_refusal(socket: &Path) -> String {
    format!(
        "the server at {} {NO_BOUND_LISTENER}, and this computer has {NO_PRIVATE_ADDRESS} \
         (no tailnet) for paired mode to bind, so [policy] mode was left unset and none was \
         minted; sign in to Tailscale and rerun `phux pair`",
        socket.display()
    )
}

/// One line when a mode is set and something else left the listener unbound.
pub(super) fn other_unbound_refusal(socket: &Path, disabled: &[String]) -> String {
    let why = if disabled.is_empty() {
        String::new()
    } else {
        format!(" ({})", disabled.join("; "))
    };
    format!(
        "the server at {} {NO_BOUND_LISTENER}{why}, so none was minted; open one, panes kept: \
         `phux service install --adopt --quic 0.0.0.0:8788`",
        socket.display()
    )
}

/// [`ensure_remote_listener`] on the terminal and the real server; a
/// refusal is reported (one JSON error line under `json`) as its exit code.
pub(super) fn bound_remote_listener(
    socket: &Path,
    enable: bool,
    json: bool,
) -> Result<LiveListeners, std::process::ExitCode> {
    ensure_remote_listener(
        socket,
        enable,
        json,
        &mut StdinModePrompt,
        &mut LiveListenerSetup { socket },
    )
    .inspect(|_| {
        if !json {
            warn!(
                "this computer runs phux 2.0; an app that speaks 1.x can pair, and is then told \
                 to update"
            );
        }
    })
    .map_err(|refusal| refuse(json, &refusal))
}

/// Report a mint refusal: `pair: ...` on stderr, or under `json` the shared
/// error document with the same words, so a caller matching them still can.
/// Exit 1.
pub(super) fn refuse(json: bool, refusal: &str) -> std::process::ExitCode {
    use crate::commands::json_err::{CliError, codes, emit};
    emit(
        json,
        &CliError::new(
            codes::CLI_ERROR,
            format!("pair: {refusal}"),
            "`phux doctor` shows what can reach this computer",
        ),
        1,
    )
}

/// The listeners a mint may use. A bound listener is returned as the server
/// reported it. An unset `[policy] mode` is the one case that offers to
/// write `paired` and restart, and only when an overlay address exists for
/// it to bind; any other unbound cause is a refusal.
pub(super) fn ensure_remote_listener(
    socket: &Path,
    enable: bool,
    json: bool,
    prompt: &mut dyn ModePrompt,
    setup: &mut dyn ListenerSetup,
) -> Result<LiveListeners, String> {
    let disabled = match setup.query() {
        Ok(live) => return Ok(live),
        Err(ListenerQueryError::Unavailable(message)) => return Err(message),
        Err(ListenerQueryError::Unbound { disabled }) => disabled,
    };
    match setup.policy_mode() {
        Err(err) => {
            return Err(format!(
                "the server at {} {NO_BOUND_LISTENER}, and [policy] mode could not be read ({err})",
                socket.display()
            ));
        }
        Ok(Some(_)) => return Err(other_unbound_refusal(socket, &disabled)),
        Ok(None) => {}
    }
    // Paired mode binds overlay addresses, and any `--quic`/`--listen` the
    // unset mode refused. With neither, the write and restart would change
    // the config and still leave nothing bound.
    let refused = ListenerDisabledReason::PolicyModeRefused.as_str();
    let explicit = disabled.iter().any(|row| row.contains(refused));
    if !explicit && !setup.has_private_address() {
        return Err(no_private_address_refusal(socket));
    }
    if !accept_paired_mode(enable, json, prompt) {
        return Err(mode_unset_refusal(socket));
    }
    setup.write_paired()?;
    setup.rebind()?;
    bound_or_refusal(socket, setup.query())
}

/// A listener query whose unbound answer is the mode-agnostic refusal.
pub(super) fn bound_or_refusal(
    socket: &Path,
    queried: Result<LiveListeners, ListenerQueryError>,
) -> Result<LiveListeners, String> {
    queried.map_err(|err| match err {
        ListenerQueryError::Unavailable(message) => message,
        ListenerQueryError::Unbound { disabled } => other_unbound_refusal(socket, &disabled),
    })
}

#[cfg(test)]
mod tests;
