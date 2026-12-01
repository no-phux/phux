//! Named folders the server serves (`docs/share.md`).
//!
//! On unless `[share] enabled` is false. A `SHARE` command then reads,
//! writes, lists, removes, or follows a file in one configured folder. The
//! folder is a directory the server holds open, and `<state>/share/<name>.db`
//! records each file's revision and a change journal.

mod bulk;
mod db;
mod journal;
mod journal_trash;
mod journal_wake;
mod rate;
mod scan;
mod store;
mod trash;

use std::path::Path;
use std::time::Duration;

use phux_protocol::share::{MAX_SHARE_WAIT_SECS, ShareAnswer, ShareCode, ShareRequest};
use phux_protocol::wire::frame::{CommandResult, CommandValue, ErrorCode};
use tokio_util::sync::CancellationToken;

use store::ShareStore;

/// Whether this share removal is past the bulk-delete rail and must be held.
pub(crate) fn hold_share_rm(
    command: &phux_protocol::wire::frame::Command,
    credential: &str,
    limit: u32,
    window_secs: u64,
) -> bool {
    bulk::hold_share_rm(command, credential, limit, window_secs)
}

/// The rail key for one connection. A credential id is stable across that
/// credential's connections. The owner has none, so every owner connection
/// shares `owner` instead of a per-connection client id.
pub(crate) fn credential_key(credential_id: Option<&str>, client: u64) -> String {
    let _ = client;
    match credential_id {
        Some(id) if !id.is_empty() => id.to_owned(),
        _ => "owner".to_owned(),
    }
}

/// The key the removal guard counts. The store records the same key.
pub(crate) fn guard_rail_key(credential_id: Option<&str>, client: u64) -> String {
    credential_key(credential_id, client)
}

/// The key a share command records. `actor` is the credential id, or empty
/// for the owner.
pub(crate) fn store_rail_key(actor: &str) -> String {
    let id = if actor.is_empty() { None } else { Some(actor) };
    credential_key(id, 0)
}

/// Count one removal that finished, under the same key [`credential_key`] uses.
pub(crate) fn record_share_rm(credential: &str, window_secs: u64) {
    bulk::record_remove(credential, window_secs);
}

/// Run one `SHARE` command.
///
/// `enabled` false answers [`ErrorCode::Unavailable`] and does not open a
/// folder. Anything else is a JSON [`ShareAnswer`].
#[must_use]
pub fn handle(
    cfg: &phux_config::ShareCfg,
    state_dir: &Path,
    name: &str,
    request: ShareRequest,
    actor: &str,
) -> CommandResult {
    if !cfg.enabled {
        return CommandResult::error(
            ErrorCode::Unavailable,
            "share is off: set [share] enabled = true",
        );
    }
    if let Some(answer) = empty_hub(&cfg.entries, &request) {
        return json(&answer);
    }
    let mut store = match prepare(&cfg.entries, state_dir, name) {
        Ok(store) => store,
        Err(code) => return json(&ShareAnswer::Error { code, detail: None }),
    };
    store.set_actor(actor);
    store.set_limits(cfg);
    let rail = store_rail_key(actor);
    store.set_rail(&rail, cfg.bulk_delete_window_secs);
    json(&store.perform(request))
}

/// `changes` with a wait. The answer is sent as soon as a row with
/// `seq > after` is durable, or empty when `wait_secs` elapses.
///
/// Dropping this future abandons the wait. The connection task does that
/// when the caller drops the stream, as the satellite mail wait does: the
/// journal is only read, so nothing is taken.
async fn watch(
    enabled: bool,
    entries: &[phux_config::ShareEntry],
    state_dir: &Path,
    name: &str,
    request: ShareRequest,
    cancel: &CancellationToken,
    lens: journal::FeedLens,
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
        return share_error(ShareCode::Forbidden);
    };
    let entries = entries.to_vec();
    let state_dir = state_dir.to_path_buf();
    let name = name.to_owned();
    let database = state_dir.join("share").join(format!("{name}.db"));
    let hub = journal::wake(&database.to_string_lossy());
    let wait = Duration::from_secs(wait_secs.min(MAX_SHARE_WAIT_SECS));
    let deadline = tokio::time::Instant::now() + wait;
    let mut opened: Option<ShareStore> = None;
    loop {
        if cancel.is_cancelled() {
            return json(&ShareAnswer::Changes {
                changes: Vec::new(),
                cursor: after,
            });
        }
        // Compare the published head before any database lock. A caught-up
        // waiter waits. Opening the store, including its migration, is on
        // the same blocking thread as the read.
        let head = hub.head();
        let caught_up = head == after;
        if opened.is_none()
            || !caught_up
            || wait.is_zero()
            || tokio::time::Instant::now() >= deadline
        {
            let polled = blocking_read(
                opened.take(),
                &entries,
                &state_dir,
                &name,
                &lens,
                after,
                limit,
            )
            .await;
            opened = match polled {
                Ok((_store, answer))
                    if !pending(&answer)
                        || wait.is_zero()
                        || tokio::time::Instant::now() >= deadline =>
                {
                    return json(&answer);
                }
                Ok((store, _)) => Some(store),
                Err(code) => return share_error(code),
            };
        }
        let notified = hub.notified();
        tokio::pin!(notified);
        let _ = notified.as_mut().enable();
        if hub.head() != head {
            continue;
        }
        tokio::select! {
            biased;
            () = cancel.cancelled() => {
                return json(&ShareAnswer::Changes {
                    changes: Vec::new(),
                    cursor: after,
                });
            }
            () = &mut notified => {}
            () = tokio::time::sleep_until(deadline) => {
                return match blocking_read(
                    opened.take(),
                    &entries,
                    &state_dir,
                    &name,
                    &lens,
                    after,
                    limit,
                )
                .await
                {
                    Ok((_, answer)) => json(&answer),
                    Err(code) => share_error(code),
                };
            }
        }
    }
}

async fn blocking_read(
    store: Option<ShareStore>,
    entries: &[phux_config::ShareEntry],
    state_dir: &Path,
    name: &str,
    lens: &journal::FeedLens,
    after: u64,
    limit: u32,
) -> Result<(ShareStore, ShareAnswer), ShareCode> {
    let entries = entries.to_vec();
    let state_dir = state_dir.to_path_buf();
    let name = name.to_owned();
    let lens = lens.clone();
    tokio::task::spawn_blocking(move || {
        open_and_read(store, &entries, &state_dir, &name, lens, after, limit)
    })
    .await
    .unwrap_or(Err(ShareCode::Forbidden))
}

fn open_and_read(
    store: Option<ShareStore>,
    entries: &[phux_config::ShareEntry],
    state_dir: &Path,
    name: &str,
    lens: journal::FeedLens,
    after: u64,
    limit: u32,
) -> Result<(ShareStore, ShareAnswer), ShareCode> {
    let mut store = match store {
        Some(store) => store,
        None => prepare(entries, state_dir, name)?,
    };
    store.set_lens(lens);
    store
        .poll_changes(after, limit)
        .map(|answer| (store, answer))
        .map_err(|_| ShareCode::Forbidden)
}

/// Start the external-change scan. It looks every 30 seconds.
pub(crate) fn spawn_scan(state: &crate::state::SharedState, token: &CancellationToken) {
    scan::spawn(state.clone(), token.clone());
}

/// `changes`, including a wait of zero. `viewer` is the credential id and
/// the connection's scope strings.
pub(crate) async fn follow(
    enabled: bool,
    entries: &[phux_config::ShareEntry],
    state_dir: &Path,
    name: &str,
    request: ShareRequest,
    cancel: &CancellationToken,
    viewer: (bool, &str, &[String]),
) -> CommandResult {
    let (local_owner, actor, scopes) = viewer;
    watch(
        enabled,
        entries,
        state_dir,
        name,
        request,
        cancel,
        journal::FeedLens::from_principal(actor, scopes, local_owner),
    )
    .await
}

/// Change-feed waits per connection. Checkout and credentials do not share it.
pub(crate) const FEED_PER_CONNECTION: usize = 4;

pub(crate) struct FeedPermit {
    client: crate::state::ClientId,
    _slot: tokio::sync::OwnedSemaphorePermit,
}

static FEED_POOL: std::sync::LazyLock<std::sync::Arc<tokio::sync::Semaphore>> =
    std::sync::LazyLock::new(|| std::sync::Arc::new(tokio::sync::Semaphore::new(32)));
static FEED_HELD: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<crate::state::ClientId, usize>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

pub(crate) fn try_feed_permit(client: crate::state::ClientId) -> Option<FeedPermit> {
    let mut held = FEED_HELD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let count = held.entry(client).or_insert(0);
    if *count >= FEED_PER_CONNECTION {
        return None;
    }
    let slot = FEED_POOL.clone().try_acquire_owned().ok()?;
    *count += 1;
    Some(FeedPermit {
        client,
        _slot: slot,
    })
}

impl Drop for FeedPermit {
    fn drop(&mut self) {
        let mut held = FEED_HELD
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(count) = held.get_mut(&self.client) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                held.remove(&self.client);
            }
        }
    }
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
    let mut store = ShareStore::open(&root, &database).map_err(|_| ShareCode::Forbidden)?;
    store.set_share(name);
    Ok(store)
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
            baselined: false,
        },
        ShareRequest::Read { .. }
        | ShareRequest::Write { .. }
        | ShareRequest::Rm { .. }
        | ShareRequest::Restore { .. }
        | ShareRequest::Changes { .. } => ShareAnswer::Error {
            code: ShareCode::NotFound,
            detail: None,
        },
    })
}

const fn pending(answer: &ShareAnswer) -> bool {
    matches!(answer, ShareAnswer::Changes { changes, .. } if changes.is_empty())
}

fn share_error(code: ShareCode) -> CommandResult {
    json(&ShareAnswer::Error { code, detail: None })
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
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod rails_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
