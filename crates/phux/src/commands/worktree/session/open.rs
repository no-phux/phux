//! Idempotent worktree opening is a host ensure, never an exists/create race.
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use phux_client::attach::connection::Connection;
use phux_client::org::{self, OrgError};
use phux_protocol::wire::frame::{Committed, ExecState, LaunchSpec, SessionLifetime};

use crate::commands::server_target::ServerTarget;
use crate::commands::two;
use crate::commands::worktree::binding::{
    bindings, live_sessions, made_in, may_be_from, own_directory,
};
use crate::commands::worktree::{Refusal, binding_json, report, resolve_target, session_name_for};
use crate::commands::{attach, cli_runtime, ensure_socket_path_fits, new};

pub(in crate::commands::worktree) fn run_open(
    target: &str,
    repo: &Path,
    socket: Option<PathBuf>,
    attach: bool,
    json: bool,
) -> ExitCode {
    let (_root, entry) = match resolve_target(target, repo) {
        Ok(found) => found,
        Err(err) => return report(json, &err),
    };
    let derived = session_name_for(&entry.path);
    let socket_path = socket.unwrap_or_else(phux_config::socket::default_socket_path);
    if let Err(code) = ensure_socket_path_fits(&socket_path) {
        return code;
    }
    if attach {
        if let Err(code) = attach::interactive_tty_preflight() {
            return code;
        }
        if let Err(code) = attach::nested_attach_guard(&socket_path) {
            return code;
        }
    }
    let name = match session_to_open(&socket_path, &entry.path, derived) {
        Ok(name) => name,
        Err(refusal) => return report(json, &refusal),
    };
    let want = two::worktree::Wanted {
        name: &name,
        path: &entry.path,
        branch: entry.branch.as_deref(),
        command: Vec::new(),
        attach,
        json,
        open: true,
    };
    two::worktree::bind(&socket_path, want)
}

/// The session this worktree already has, whatever it is called, else
/// `derived` for a new one; refused when another checkout's session has that
/// name.
fn session_to_open(socket: &Path, path: &Path, derived: String) -> Result<String, Refusal> {
    let sessions = live_sessions(Some(socket)).unwrap_or_default();
    let binding = bindings(&sessions, path);
    if let Some(name) = binding.session(&derived) {
        return Ok(name.to_owned());
    }
    match binding.namesake {
        // One that doesn't say where it was made may be this worktree's own.
        Some(other) if !may_be_from(other, path) => Err(Refusal::workspace(
            format!("session '{derived}' {}", made_in(other)),
            "rename that session with `phux rename`, then retry",
        )),
        _ => Ok(derived),
    }
}

#[cfg(test)]
mod tests;
