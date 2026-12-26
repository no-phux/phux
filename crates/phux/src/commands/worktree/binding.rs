//! Which session a worktree has: the one that recorded its checkout when it
//! was made. A name is shared too easily to act on: two repositories can each
//! have a worktree called `example`, and sessions get renamed.

use std::path::Path;

use phux_client::project_identity;
use phux_client::selector;
use phux_client::session::{DIRECTORY, recorded_checkout, same_place, sessions_at_checkout};
use phux_config::socket::default_socket_path;
use phux_core::project_identity::{MAX_ATTR_BYTES, attr};
use phux_protocol::wire::info::SessionInfo;

use crate::commands::{cli_runtime, server_target::ServerTarget};

use super::{Consent, Refusal, session_name_for};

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

/// Whether `session` was made for the worktree at `path`: `phux worktree` and
/// `phux project open` record it as the session's own directory
/// ([`own_directory`]), where any other session has only its repository.
fn made_for(session: &SessionInfo, path: &Path) -> bool {
    let own = session.attrs.iter().find(|(name, _)| name == DIRECTORY);
    own.is_some_and(|(_, directory)| same_place(Path::new(directory), path))
}

/// The attribute that marks a new session as made for the worktree at `path`;
/// none for a path too long to record.
pub(super) fn own_directory(path: &Path) -> Vec<(String, String)> {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let text = path.to_str().filter(|text| text.len() <= MAX_ATTR_BYTES);
    (text
        .map(|text| (DIRECTORY.to_owned(), text.to_owned()))
        .into_iter())
    .collect()
}

/// Whether `session` may have been made in the worktree at `path` though it
/// does not say so: it recorded no checkout, or one that has since moved away
/// from a checkout of the same repository.
pub(super) fn may_be_from(session: &SessionInfo, path: &Path) -> bool {
    let Some(recorded) = recorded_checkout(&session.attrs) else {
        return true;
    };
    let host = crate::commands::ls::local_hostname();
    let project = || project_identity::discover(path, &host, None).map(|project| project.id);
    let recorded_project = session.attrs.iter().find(|(name, _)| name == attr::ID);
    !Path::new(recorded).exists()
        && recorded_project.is_some_and(|(_, id)| project().as_ref() == Some(id))
}

/// Where a session that is not this worktree's was made, in words.
pub(super) fn made_in(session: &SessionInfo) -> String {
    recorded_checkout(&session.attrs).map_or_else(
        || "recorded no checkout".to_owned(),
        |checkout| format!("belongs to {checkout}"),
    )
}

/// What a removal did about the worktree's sessions.
#[derive(Debug, Default)]
pub(super) struct Ended {
    /// The session it ended.
    pub(super) session: Option<String>,
    /// A session with the worktree's name that it left alone.
    pub(super) left_running: Option<String>,
}

/// End the session made in this worktree and wait until it is gone. Runs
/// before git, which refuses to remove a worktree a shell still holds open.
/// Refuses, without `consent`, where the caller may not expect what happens:
/// the session has another name and `phux worktree` did not make it, or one
/// that would be left running may be the worktree's own. Several leave it
/// unclear what to end, so none is.
pub(super) fn end_bound_session(
    path: &Path,
    socket: Option<&Path>,
    consent: Consent,
    json: bool,
) -> Result<Ended, Refusal> {
    let sessions = live_sessions(socket).unwrap_or_default();
    let binding = bindings(&sessions, path);
    let name = match binding.here.as_slice() {
        [] => None,
        [only]
            if consent.end_session
                || only.name == session_name_for(path)
                || made_for(only, path) =>
        {
            Some(only.name.as_str())
        }
        [only] => {
            return Err(Refusal::workspace(
                format!(
                    "this would end session '{}', which was made in {}; worktree left in place",
                    only.name,
                    path.display()
                ),
                "pass --end-session to end it too, or end it with `phux kill` and retry",
            ));
        }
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

    if let Some(other) = binding.namesake {
        if !consent.leave_doubtful && may_be_from(other, path) {
            return Err(Refusal::workspace(
                format!(
                    "session '{}' may be running in {}: it {}; worktree left in place",
                    other.name,
                    path.display(),
                    made_in(other)
                ),
                "end or rename that session and retry, or pass --force, which leaves it running \
                 and discards uncommitted changes",
            ));
        }
        if !json {
            outln!("left session {} running: it {}", other.name, made_in(other));
        }
    }
    let left_running = binding.namesake.map(|other| other.name.clone());
    let Some(name) = name else {
        return Ok(Ended {
            session: None,
            left_running,
        });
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
                "session '{name}' did not shut down within {WAIT_FOR_KILL_MS}ms — worktree left in place; retry once its processes exit"
            ),
            "retry once the session's processes exit",
        ));
    }

    if !json {
        outln!("killed session {name}");
    }
    Ok(Ended {
        session: Some(name.to_owned()),
        left_running,
    })
}

/// Close the session named `name` through the same plan as `phux kill`, saying
/// nothing: the caller's document may be all that stdout holds.
fn kill_session(name: &str, socket: Option<&Path>) -> Result<(), String> {
    let socket_path = socket.map_or_else(default_socket_path, Path::to_path_buf);
    #[cfg(feature = "line2")]
    if let Some(closed) = crate::commands::two::worktree::close(name, &socket_path) {
        return closed;
    }
    let selector = selector::parse(name).map_err(|err| err.to_string())?;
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
    #[cfg(feature = "line2")]
    if let Some(sessions) = crate::commands::two::worktree::sessions(&socket_path) {
        return sessions.ok();
    }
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
