//! The agent that ssh asks for keys, for an app that has no shell's.

use std::path::Path;

static AGENT: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Name the SSH agent socket every login from this process uses.
///
/// For an app that did not inherit a shell's `SSH_AUTH_SOCK`. The first call
/// stands. An `IdentityAgent` in the user's ssh config still wins, as it
/// does over the environment.
pub fn set_agent(socket: std::path::PathBuf) {
    let _ = AGENT.set(socket);
}

/// The agent socket [`set_agent`] named.
#[must_use]
pub fn agent() -> Option<&'static Path> {
    AGENT.get().map(std::path::PathBuf::as_path)
}

/// Whether a login from this process can reach an agent at all.
pub(super) fn agent_known() -> bool {
    agent().is_some() || std::env::var_os("SSH_AUTH_SOCK").is_some()
}

/// Point `command`, an ssh that logs in, at the agent from [`set_agent`].
pub(super) fn use_agent(command: &mut tokio::process::Command) {
    agent_env(command, agent());
}

pub(super) fn agent_env(command: &mut tokio::process::Command, socket: Option<&Path>) {
    if let Some(socket) = socket {
        command.env("SSH_AUTH_SOCK", socket);
    }
}
