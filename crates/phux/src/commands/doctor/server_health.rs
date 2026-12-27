//! Server health: crash loops, stale builds, and supervisor units.

use std::path::Path;

use super::Check;

/// The servers that run another phux than this one, each with the command that
/// takes it along. The one at `socket` has a check of its own that says so.
pub(super) fn check_behind(named: Option<&Path>, socket: &Path) -> Vec<Check> {
    let behind = crate::commands::upgrade::all::behind(named).into_iter();
    let behind = behind.filter(|one| one.socket != socket);
    behind.map(|one| behind_check(&one)).collect()
}

fn behind_check(one: &crate::commands::update::Served) -> Check {
    use crate::commands::update::handoff::command;
    let theirs = one.went.detail().unwrap_or_default();
    let command = command(&one.socket, one.is_usual);
    Check::warn(
        "server-version",
        format!(
            "the server at {} is {theirs}; this phux is {}",
            one.socket.display(),
            env!("PHUX_VERSION_LABEL")
        ),
        format!("`{command}` takes it along; what runs in it goes on"),
    )
}

#[cfg(test)]
mod tests;
