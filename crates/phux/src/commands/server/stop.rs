//! `phux server stop`: name what ends with the server, ask, then stop it as
//! `phux kill --server` does.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_config::socket::{SocketState, default_socket_path, probe};

/// Sessions named one by one before the rest are only counted.
const NAMED: usize = 5;

/// See the module docs.
pub(super) fn run(socket: Option<PathBuf>, yes: bool, json: bool) -> ExitCode {
    let socket_path = socket.unwrap_or_else(default_socket_path);
    with(&socket_path, yes, json, || {
        crate::commands::kill::run_kill_server(Some(socket_path.clone()))
    })
}

/// Ask, and let `end` stop it.
pub(crate) fn with(
    socket_path: &Path,
    yes: bool,
    json: bool,
    end: impl FnOnce() -> ExitCode,
) -> ExitCode {
    // With no server there is nothing to ask about, and the stop says so.
    if !yes && probe(socket_path) == SocketState::Live {
        let action = action(socket_path);
        if let Err(code) = crate::commands::confirm::confirmed_for(json, yes, &action) {
            return code;
        }
    }
    crate::output::prose_as_json(json, "server stop", end)
}

/// The question, with what the server says it runs. One that does not
/// answer is asked about all the same.
fn action(socket_path: &Path) -> String {
    super::serve::runs(socket_path).map_or_else(whatever, |(count, names)| ending(count, &names))
}

fn whatever() -> String {
    "stop the server and every program in it".to_owned()
}

fn ending(panes: usize, names: &[String]) -> String {
    if panes == 0 {
        return "stop the server, which runs no program".to_owned();
    }
    let listed = names[..names.len().min(NAMED)].join(", ");
    let more = match names.len().saturating_sub(NAMED) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    let programs = if panes == 1 { "program" } else { "programs" };
    let sessions = if names.len() == 1 {
        "session"
    } else {
        "sessions"
    };
    format!(
        "stop the server and end {panes} {programs} in {} {sessions} ({listed}{more})",
        names.len()
    )
}
