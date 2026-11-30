//! Named folders the server serves (`docs/share.md`).
//!
//! On unless `[share] enabled` is false. A `SHARE` command then reads,
//! writes, lists, removes, or follows a file in one configured folder. The
//! folder is a directory the server holds open, and `<state>/share/<name>.db`
//! records each file's revision and a change journal.

mod db;
mod journal;
mod scan;
mod store;

use std::path::Path;
use std::time::Duration;

use phux_protocol::share::{MAX_SHARE_WAIT_SECS, ShareAnswer, ShareCode, ShareRequest};
use phux_protocol::wire::frame::{CommandResult, CommandValue, ErrorCode};
use tokio_util::sync::CancellationToken;

use store::ShareStore;

/// Run one `SHARE` command.
///
/// `enabled` false answers [`ErrorCode::Unavailable`] and does not open a
/// folder. Anything else is a JSON [`ShareAnswer`].
#[must_use]
pub fn handle(
    enabled: bool,
    entries: &[phux_config::ShareEntry],
    state_dir: &Path,
    name: &str,
    request: ShareRequest,
    actor: &str,
) -> CommandResult {
    if !enabled {
        return CommandResult::error(
            ErrorCode::Unavailable,
            "share is off: set [share] enabled = true",
        );
    }
    if let Some(answer) = empty_hub(entries, &request) {
        return json(&answer);
    }
    let mut store = match prepare(entries, state_dir, name) {
        Ok(store) => store,
        Err(code) => return json(&ShareAnswer::Error { code }),
    };
    store.set_actor(actor);
    json(&store.perform(request))
}

/// `changes` with a wait. The answer is sent as soon as a row with
/// `seq > after` is durable, or empty when `wait_secs` elapses.
///
/// Dropping this future abandons the wait. The connection task does that
/// when the caller drops the stream, as the satellite mail wait does: the
/// journal is only read, so nothing is taken.
pub async fn watch(
    enabled: bool,
    entries: &[phux_config::ShareEntry],
    state_dir: &Path,
    name: &str,
    request: ShareRequest,
    cancel: &CancellationToken,
) -> CommandResult {
    if !enabled {
        return CommandResult::error(
            ErrorCode::Unavailable,
            "share is off: set [share] enabled = true",
        );
    }
    if let Some(answer) = empty_hub(entries, &request) {
        return json(&answer);
    }
    let ShareRequest::Changes {
        after,
        wait_secs,
        limit,
    } = request
    else {
        return json(&ShareAnswer::Error {
            code: ShareCode::Forbidden,
        });
    };
    let mut store = match prepare(entries, state_dir, name) {
        Ok(store) => store,
        Err(code) => return json(&ShareAnswer::Error { code }),
    };
    let wait = Duration::from_secs(wait_secs.min(MAX_SHARE_WAIT_SECS));
    let deadline = tokio::time::Instant::now() + wait;
    let hub = journal::wake();
    loop {
        if cancel.is_cancelled() {
            return json(&ShareAnswer::Changes {
                changes: Vec::new(),
            });
        }
        let notified = hub.notified();
        tokio::pin!(notified);
        let _ = notified.as_mut().enable();
        let Ok(answer) = store.poll_changes(after, limit) else {
            return json(&ShareAnswer::Error {
                code: ShareCode::Forbidden,
            });
        };
        if !pending(&answer) || wait.is_zero() || tokio::time::Instant::now() >= deadline {
            return json(&answer);
        }
        tokio::select! {
            biased;
            () = cancel.cancelled() => {
                return json(&ShareAnswer::Changes { changes: Vec::new() });
            }
            () = &mut notified => {}
            () = tokio::time::sleep_until(deadline) => {
                return store.poll_changes(after, limit).map_or_else(
                    |_| {
                        json(&ShareAnswer::Error {
                            code: ShareCode::Forbidden,
                        })
                    },
                    |answer| json(&answer),
                );
            }
        }
    }
}

/// Start the external-change scan. It looks every 30 seconds.
pub(crate) fn spawn_scan(state: &crate::state::SharedState, token: &CancellationToken) {
    scan::spawn(state.clone(), token.clone());
}

fn prepare(
    entries: &[phux_config::ShareEntry],
    state_dir: &Path,
    name: &str,
) -> Result<ShareStore, ShareCode> {
    let Some(entry) = entries.iter().find(|entry| entry.name == name) else {
        return Err(ShareCode::NotFound);
    };
    let root = phux_config::resolve_share_root(&entry.path).map_err(|_| ShareCode::InvalidPath)?;
    let database = state_dir.join("share").join(format!("{name}.db"));
    ShareStore::open(&root, &database).map_err(|_| ShareCode::Forbidden)
}

/// An empty entry list exposes nothing and does not open a store.
fn empty_hub(entries: &[phux_config::ShareEntry], request: &ShareRequest) -> Option<ShareAnswer> {
    if !entries.is_empty() {
        return None;
    }
    Some(match request {
        ShareRequest::Ls { prefix } => ShareAnswer::Ls {
            prefix: prefix.clone(),
            entries: Vec::new(),
        },
        ShareRequest::Read { .. }
        | ShareRequest::Write { .. }
        | ShareRequest::Rm { .. }
        | ShareRequest::Changes { .. } => ShareAnswer::Error {
            code: ShareCode::NotFound,
        },
    })
}

const fn pending(answer: &ShareAnswer) -> bool {
    matches!(answer, ShareAnswer::Changes { changes } if changes.is_empty())
}

fn json(answer: &ShareAnswer) -> CommandResult {
    serde_json::to_string(answer).map_or_else(
        |_| {
            CommandResult::error(
                ErrorCode::InvalidCommand,
                "share answer could not be encoded",
            )
        },
        |text| CommandResult::OkWith(CommandValue::Json(text)),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
