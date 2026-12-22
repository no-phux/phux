//! Which session a worktree has: the one that recorded its checkout when it
//! was made. A name is shared too easily to act on: two repositories can each
//! have a worktree called `example`, and sessions get renamed.

use std::path::Path;

use phux_client::selector;
use phux_client::session::{recorded_checkout, sessions_at_checkout};
use phux_config::socket::default_socket_path;
use phux_protocol::wire::info::SessionInfo;

use crate::commands::{cli_runtime, server_target::ServerTarget};

use super::{Refusal, session_name_for};

/// What the live sessions say about one worktree.
pub(super) struct Binding<'a> {
    /// Sessions made in this checkout.
    pub(super) here: Vec<&'a SessionInfo>,
    /// A session with the name this worktree would give its own, but made
    /// elsewhere or with no recorded checkout.
    pub(super) namesake: Option<&'a SessionInfo>,
}

impl Binding<'_> {
    /// The session to open: the one with the worktree's own name, else the
    /// first.
    pub(super) fn session(&self, derived: &str) -> Option<&str> {
        let own = self.here.iter().find(|session| session.name == derived);
        own.or_else(|| self.here.first())
            .map(|session| session.name.as_str())
    }
}

/// How `sessions` are bound to the worktree at `path`.
pub(super) fn bindings<'a>(sessions: &'a [SessionInfo], path: &Path) -> Binding<'a> {
    let here = sessions_at_checkout(sessions, path);
    let derived = session_name_for(path);
    let namesake = sessions
        .iter()
        .find(|session| session.name == derived)
        .filter(|named| here.iter().all(|session| session.id != named.id));
    Binding { here, namesake }
}

/// Where a session that is not this worktree's was made, in words.
pub(super) fn made_in(session: &SessionInfo) -> String {
    recorded_checkout(&session.attrs).map_or_else(
        || "recorded no checkout".to_owned(),
        |checkout| format!("belongs to {checkout}"),
    )
}

/// End the session made in this worktree and wait until it is gone; returns
/// its name, or `None` when there was none. Runs before git, which refuses to
/// remove a worktree a shell still holds open. Several leave it unclear what
/// the caller means to end, so none is.
pub(super) fn end_bound_session(
    path: &Path,
    socket: Option<&Path>,
    json: bool,
) -> Result<Option<String>, Refusal> {
    let sessions = live_sessions(socket).unwrap_or_default();
    let binding = bindings(&sessions, path);
    let name = match binding.here.as_slice() {
        [] => {
            if let Some(other) = binding.namesake.filter(|_| !json) {
                outln!("left session {} running: it {}", other.name, made_in(other));
            }
            return Ok(None);
        }
        [only] => only.name.as_str(),
        several => {
            let names: Vec<_> = several.iter().map(|s| s.name.as_str()).collect();
            return Err(Refusal::workspace(
                format!(
                    "{} has {} sessions ({}); worktree left in place",
                    path.display(),
                    names.len(),
                    names.join(", ")
                ),
                "end the ones you no longer need with `phux kill`, then retry",
            ));
        }
    };

    // `phux worktree rm` names this worktree, and removing it means ending
    // the session bound to it: the verb itself is the consent the dangerous
    // kill needs, so it does not ask again.
    kill_session(name, socket).map_err(|err| {
        Refusal::workspace(
            format!(
                "could not kill session '{name}' bound to {}; worktree left in place: {err}",
                path.display()
            ),
            "kill the session yourself with `phux kill`, then retry",
        )
    })?;

    // `kill` returns once accepted, not once the panes are gone; wait so git
    // does not find the cwd still held.
    if !wait_for_session_gone(name, socket) {
        return Err(Refusal::workspace(
            format!(
                "session '{name}' did not shut down within {WAIT_FOR_KILL_MS}ms — worktree left in place; retry, or pass --force once its processes exit"
            ),
            "retry once the session's processes exit",
        ));
    }

    if !json {
        outln!("killed session {name}");
    }
    Ok(Some(name.to_owned()))
}

/// Close the session named `name` through the same plan as `phux kill`, saying
/// nothing: the caller's document may be all that stdout holds.
fn kill_session(name: &str, socket: Option<&Path>) -> Result<(), String> {
    let selector = selector::parse(name).map_err(|err| err.to_string())?;
    let socket_path = socket.map_or_else(default_socket_path, Path::to_path_buf);
    let rt = cli_runtime().map_err(|_| "no async runtime".to_owned())?;
    rt.block_on(async {
        let server = ServerTarget::local(&socket_path);
        let mut conn = server.connect().await.map_err(|err| err.to_string())?;
        let mut notices = Vec::new();
        let plan = phux_client::kill::resolve(&mut conn, &selector, name, None, &mut notices)
            .await
            .map_err(|err| err.to_string())?;
        plan.run(&mut conn).await.map_err(|err| err.to_string())
    })
    .map(drop)
}

/// How long `remove` waits for a killed session to leave the snapshot.
const WAIT_FOR_KILL_MS: u64 = 3000;

/// Poll interval while waiting for teardown. Small relative to the budget so
/// the common case (already gone) costs one round trip.
const WAIT_POLL_MS: u64 = 50;

/// Block until no session named `name` exists or the budget runs out. An
/// unreachable server counts as gone.
fn wait_for_session_gone(name: &str, socket: Option<&Path>) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(WAIT_FOR_KILL_MS);
    loop {
        match live_session_names(socket) {
            None => return true,
            Some(names) if !names.iter().any(|live| live == name) => return true,
            Some(_) => {}
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(WAIT_POLL_MS));
    }
}

/// Session names on the server, or `None` when no server runs.
pub(crate) fn live_session_names(socket: Option<&Path>) -> Option<Vec<String>> {
    let sessions = live_sessions(socket)?;
    Some(sessions.into_iter().map(|session| session.name).collect())
}

/// The sessions on the server, or `None` when no server runs (shown as `?`
/// versus `-`).
pub(super) fn live_sessions(socket: Option<&Path>) -> Option<Vec<SessionInfo>> {
    let socket_path = socket.map_or_else(default_socket_path, Path::to_path_buf);
    let rt = cli_runtime().ok()?;
    // `sessions` never aggregates across a federation, so a degraded view is
    // still exact here.
    let snapshot = rt
        .block_on(phux_client::state::get_state(&socket_path))
        .ok()?
        .into_snapshot_ignoring_degradation();
    Some(snapshot.sessions)
}

#[cfg(test)]
mod tests;
