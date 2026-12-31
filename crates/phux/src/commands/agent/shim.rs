//! Install the agent adoption shims: plain `claude` (or `codex`, `opencode`,
//! `pi`) becomes a phux session.
//!
//! The shim is deliberately installed into a phux-owned directory and activated
//! by one bounded shell-rc block. It never overwrites the real agent binary.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

mod agents;
mod install;
mod rc;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_agents;
#[cfg(test)]
mod tests_install;
#[cfg(test)]
mod tests_stream;
mod wrapper;

pub(super) use agents::{run_install_shim, run_uninstall_shim};
pub(crate) use install::{atomic_write, installed_shim_path, installed_shim_schema};
use install::{install_claude, uninstall_claude};

const BLOCK_BEGIN: &str = "# >>> phux agent shims >>>";
const BLOCK_END: &str = "# <<< phux agent shims <<<";
const MANIFEST: &str = "claude-install.json";

/// Behavioral version of the generated wrapper, stamped into the script so
/// an installed copy (which a binary upgrade does not rewrite) can be
/// recognized as stale by `install-claude` and `phux doctor`.
pub(crate) const SHIM_SCHEMA: u32 = 12;

/// Prefix of the wrapper's schema stamp line. A `#` comment, so it is inert
/// to `/bin/sh` and greppable without executing anything.
const SCHEMA_MARKER: &str = "# phux-shim-schema: ";

/// The Claude Code hooks the installer registers: `(event, matcher, arm)`,
/// each becoming `<shim> --phux-hook <arm>`. Every arm must be handled by the
/// wrapper's `stream_state`. The idle ping after a finished turn only settles
/// the state through `done`; real asks take `blocked`.
const HOOKS: &[(&str, &str, &str)] = &[
    ("SessionStart", "", "start"),
    ("UserPromptSubmit", "", "working"),
    ("PreToolUse", "", "tool-start"),
    ("PostToolUse", "", "tool-end"),
    ("PostToolUseFailure", "", "tool-end"),
    ("PermissionRequest", "", "blocked"),
    (
        "Notification",
        "permission_prompt|elicitation_dialog",
        "blocked",
    ),
    ("Notification", "idle_prompt", "done"),
    ("Stop", "", "done"),
    ("SessionEnd", "", "clear"),
];

/// The hook events that hand unread mail to Claude, each registered beside
/// its [`HOOKS`] row as `<shim> --phux-mail <event>`. A hook of its own:
/// the lifecycle hooks print nothing, and mail does not wait behind them.
/// `phux mail hook-context` must know every one.
const MAIL_EVENTS: &[&str] = &[
    "SessionStart",
    "UserPromptSubmit",
    "PostToolUse",
    "PostToolUseFailure",
    "Stop",
];

pub(super) fn run_install_claude(shell: Option<&str>, real: Option<&Path>) -> ExitCode {
    let shell = shell.map_or_else(detected_shell, str::to_owned);
    match install_claude(&shell, real) {
        Ok(report) => {
            let shim = report.shim.display();
            match report.replaced {
                None => outln!("installed claude-in-phux shim at {shim}"),
                Some(prior) if prior >= SHIM_SCHEMA => {
                    outln!("reinstalled claude-in-phux shim at {shim} (schema {SHIM_SCHEMA})");
                }
                Some(prior) => {
                    outln!(
                        "upgraded claude-in-phux shim at {shim} (schema {prior} -> {SHIM_SCHEMA})"
                    );
                    let was = if prior <= 1 {
                        "declared an agent state on every Claude hook, which stood the \
                         server-side detector down for the whole session"
                    } else if prior == 2 {
                        "rewrote the agent record on every Claude hook, which reset the \
                         detected state at the end of every turn and made `phux agent wait` \
                         report the agent as departed"
                    } else if prior == 3 {
                        "left lifecycle timing to screen detection and could not publish \
                         the Claude Stop hook's exact `done` edge"
                    } else if prior == 4 {
                        "reported lifecycle edges to the detector but never read the hook \
                         payload, so it could not open or feed the pane's agent session \
                         stream"
                    } else if prior == 5 {
                        "fed the agent session stream lifecycle records only, so phones \
                         and other stream readers could not show the conversation"
                    } else {
                        "did not hand Claude its phux mail, which waited until Claude ran \
                         `phux mail read`"
                    };
                    outln!(
                        "schema {prior} {was}; a Claude already running picks the new shim up \
                         on its next session"
                    );
                }
            }
            outln!("activated it in {}", report.rc.display());
            outln!("open a new shell, then plain `claude` launches inside phux");
            ExitCode::SUCCESS
        }
        Err(err) => fail(&err),
    }
}

pub(super) fn run_uninstall_claude() -> ExitCode {
    match uninstall_claude() {
        Ok(Some(rc)) => {
            outln!(
                "removed claude-in-phux shim and activation from {}",
                rc.display()
            );
            ExitCode::SUCCESS
        }
        Ok(None) => {
            outln!("claude-in-phux shim is not installed");
            ExitCode::SUCCESS
        }
        Err(err) => fail(&err),
    }
}

fn detected_shell() -> String {
    std::env::var_os("SHELL")
        .and_then(|path| PathBuf::from(path).file_name().map(ToOwned::to_owned))
        .and_then(|name| name.to_str().map(str::to_owned))
        .filter(|name| matches!(name.as_str(), "zsh" | "bash" | "fish"))
        .unwrap_or_else(|| "zsh".to_owned())
}

fn fail(message: &str) -> ExitCode {
    error!("agent: {message}");
    ExitCode::FAILURE
}

struct InstallReport {
    shim: PathBuf,
    rc: PathBuf,
    /// Schema of the shim this install replaced, if one was already on disk.
    /// `None` on a first install.
    replaced: Option<u32>,
}
