//! Named folders the server serves (`docs/share.md`).
//!
//! On unless `[share] enabled` is false. A `SHARE` command then reads,
//! writes, lists, removes, or follows a file in one configured folder. The
//! folder is a directory the server holds open, and `<state>/share/<name>.db`
//! records each file's revision and a change journal.

mod bulk;
mod db;
mod grep;
mod journal;
mod journal_trash;
mod journal_wake;
mod rate;
mod scan;
mod store;
#[cfg(test)]
mod store_live;
mod trash;

use std::path::{Path, PathBuf};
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
    if let Some(message) = phux_protocol::share::path::share_exclude_fault(&cfg.excludes) {
        return CommandResult::error(ErrorCode::Unavailable, message);
    }
    if let Some(answer) = empty_hub(&cfg.entries, &request) {
        return json(&answer);
    }
    let mut store = match prepare(&cfg.entries, state_dir, name) {
        Ok(store) => store,
        Err(code) => {
            return json(&ShareAnswer::Error {
                code,
                detail: None,
                current_rev: None,
                current_sha: None,
            });
        }
    };
    store.set_actor(actor);
    if let Err(message) = store.set_limits(cfg) {
        park(store);
        return CommandResult::error(ErrorCode::Unavailable, message);
    }
    let rail = store_rail_key(actor);
    store.set_rail(&rail, cfg.bulk_delete_window_secs);
    store.set_lens(journal::FeedLens::owner());
    let answer = store.perform(request);
    park(store);
    json(&answer)
}

/// `changes` with a wait. The answer is sent as soon as a row with
/// `seq > after` is durable, or empty when `wait_secs` elapses.
///
/// Dropping this future abandons the wait. The connection task does that
/// when the caller drops the stream, as the satellite mail wait does: the
/// journal is only read, so nothing is taken.
#[cfg(test)]
async fn watch(
    cfg: &phux_config::ShareCfg,
    state_dir: &Path,
    name: &str,
    request: ShareRequest,
    cancel: &CancellationToken,
    lens: journal::FeedLens,
) -> CommandResult {
    let cfg = cfg.clone();
    let read: ShareRead = std::sync::Arc::new(move || Ok(cfg.clone()));
    watch_reading(read, state_dir, name, request, cancel, lens).await
}

async fn watch_reading(
    read: ShareRead,
    state_dir: &Path,
    name: &str,
    request: ShareRequest,
    cancel: &CancellationToken,
    lens: journal::FeedLens,
) -> CommandResult {
    let ShareRequest::Changes {
        after,
        wait_secs,
        limit,
    } = request
    else {
        return feed_error(ShareCode::Forbidden);
    };
    let state_dir = state_dir.to_path_buf();
    let name = name.to_owned();
    let database = state_dir.join("share").join(format!("{name}.db"));
    let hub = journal::wake(&database.to_string_lossy());
    let wait = Duration::from_secs(wait_secs.min(MAX_SHARE_WAIT_SECS));
    follow_head(
        FeedWait {
            read,
            state_dir,
            name,
            lens,
            after,
            limit,
        },
        hub,
        wait,
        cancel,
    )
    .await
}

pub(crate) type ShareRead =
    std::sync::Arc<dyn Fn() -> Result<phux_config::ShareCfg, String> + Send + Sync>;

struct FeedWait {
    read: ShareRead,
    state_dir: PathBuf,
    name: String,
    lens: journal::FeedLens,
    after: u64,
    limit: u32,
}

async fn follow_head(
    wait_for: FeedWait,
    hub: std::sync::Arc<journal_wake::Hub>,
    wait: Duration,
    cancel: &CancellationToken,
) -> CommandResult {
    let FeedWait {
        read,
        state_dir,
        name,
        lens,
        after,
        limit,
    } = wait_for;
    let deadline = tokio::time::Instant::now() + wait;
    let mut opened = Pooled::default();
    loop {
        if cancel.is_cancelled() {
            return abandoned(after);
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
            // The open runs on a blocking thread, which cancel cannot
            // interrupt. Drop the join so a dropped caller returns while
            // that open finishes in the background.
            match join_or_abandon(
                spawn_read(opened.take(), &read, &state_dir, &name, &lens, after, limit),
                cancel,
            )
            .await
            {
                None => return abandoned(after),
                Some(polled) => match *polled {
                    Ok((store, answer))
                        if !pending(&answer)
                            || wait.is_zero()
                            || tokio::time::Instant::now() >= deadline =>
                    {
                        opened.put(store);
                        return json(&answer);
                    }
                    Ok((store, _)) => opened.put(store),
                    Err(fail) => return open_fail(fail),
                },
            }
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
                return abandoned(after);
            }
            () = &mut notified => {}
            () = tokio::time::sleep_until(deadline) => {
                return join_or_abandon(
                    spawn_read(opened.take(), &read, &state_dir, &name, &lens, after, limit),
                    cancel,
                )
                .await
                .map_or_else(
                    || abandoned(after),
                    |polled| match *polled {
                        Ok((store, answer)) => {
                            opened.put(store);
                            json(&answer)
                        }
                        Err(fail) => open_fail(fail),
                    },
                );
            }
        }
    }
}

fn abandoned(after: u64) -> CommandResult {
    json(&ShareAnswer::Changes {
        changes: Vec::new(),
        cursor: after,
    })
}

/// `None` when the caller cancelled. The blocking open keeps running; this
/// wait does not.
async fn join_or_abandon(
    join: tokio::task::JoinHandle<Result<(ShareStore, ShareAnswer), OpenFail>>,
    cancel: &CancellationToken,
) -> Option<Box<Result<(ShareStore, ShareAnswer), OpenFail>>> {
    tokio::select! {
        biased;
        () = cancel.cancelled() => None,
        polled = join => Some(Box::new(polled.unwrap_or(Err(OpenFail::Share(ShareCode::Forbidden))))),
    }
}

fn spawn_read(
    store: Option<ShareStore>,
    read: &ShareRead,
    state_dir: &Path,
    name: &str,
    lens: &journal::FeedLens,
    after: u64,
    limit: u32,
) -> tokio::task::JoinHandle<Result<(ShareStore, ShareAnswer), OpenFail>> {
    let read = std::sync::Arc::clone(read);
    let state_dir = state_dir.to_path_buf();
    let name = name.to_owned();
    let lens = lens.clone();
    tokio::task::spawn_blocking(move || {
        let cfg = read().map_err(OpenFail::Unavailable)?;
        if !cfg.enabled {
            return Err(OpenFail::Unavailable(
                "share is off: set [share] enabled = true".to_owned(),
            ));
        }
        if let Some(message) = phux_protocol::share::path::share_exclude_fault(&cfg.excludes) {
            return Err(OpenFail::Unavailable(message));
        }
        open_and_read(store, &cfg, &state_dir, &name, lens, after, limit)
    })
}

/// A feed open failed. An exclude fault keeps its text; other failures stay
/// share codes.
enum OpenFail {
    Share(ShareCode),
    Unavailable(String),
}

fn open_fail(fail: OpenFail) -> CommandResult {
    match fail {
        OpenFail::Share(code) => feed_error(code),
        OpenFail::Unavailable(message) => CommandResult::error(ErrorCode::Unavailable, message),
    }
}

fn open_and_read(
    store: Option<ShareStore>,
    cfg: &phux_config::ShareCfg,
    state_dir: &Path,
    name: &str,
    lens: journal::FeedLens,
    after: u64,
    limit: u32,
) -> Result<(ShareStore, ShareAnswer), OpenFail> {
    let mut store = match store {
        Some(store) if root_matches(&store, cfg, name) => store,
        Some(previous) => {
            drop(previous);
            prepare(&cfg.entries, state_dir, name).map_err(OpenFail::Share)?
        }
        None => prepare(&cfg.entries, state_dir, name).map_err(OpenFail::Share)?,
    };
    // Every poll, including a store parked by an earlier command. A limit
    // or exclude changed since that open has to apply to this read.
    store.set_limits(cfg).map_err(OpenFail::Unavailable)?;
    store.set_lens(lens);
    store
        .poll_changes(after, limit)
        .map(|answer| (store, answer))
        .map_err(|_| OpenFail::Share(ShareCode::Forbidden))
}

/// Start the external-change scan. It looks every 30 seconds.
pub(crate) fn spawn_scan(state: &crate::state::SharedState, token: &CancellationToken) {
    scan::spawn(state.clone(), token.clone());
}

/// `changes`, including a wait of zero. `viewer` is the credential id and
/// the connection's scope strings.
#[cfg(test)]
pub(super) async fn follow(
    cfg: &phux_config::ShareCfg,
    state_dir: &Path,
    name: &str,
    request: ShareRequest,
    cancel: &CancellationToken,
    viewer: (bool, &str, &[String]),
) -> CommandResult {
    let cfg = cfg.clone();
    let read: ShareRead = std::sync::Arc::new(move || Ok(cfg.clone()));
    follow_reading(read, state_dir, name, request, cancel, viewer).await
}

/// A change feed that re-reads `[share]` on every poll. A failed read is
/// `unavailable`; it is not replaced with a startup snapshot.
pub(crate) async fn follow_reading(
    read: ShareRead,
    state_dir: &Path,
    name: &str,
    request: ShareRequest,
    cancel: &CancellationToken,
    viewer: (bool, &str, &[String]),
) -> CommandResult {
    let (local_owner, actor, scopes) = viewer;
    watch_reading(
        read,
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

fn feed_error(code: ShareCode) -> CommandResult {
    json(&ShareAnswer::Error {
        code,
        detail: None,
        current_rev: None,
        current_sha: None,
    })
}

fn root_matches(store: &ShareStore, cfg: &phux_config::ShareCfg, name: &str) -> bool {
    let Some(entry) = cfg.entries.iter().find(|entry| entry.name == name) else {
        return false;
    };
    phux_config::resolve_share_root(&entry.path).is_ok_and(|root| store.root_path() == root)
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
    let key = database.to_string_lossy().into_owned();
    if let Some(mut store) = pool()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&key)
        && store.root_path() == root
    {
        store.set_share(name);
        return Ok(store);
    }
    let mut store = ShareStore::open(&root, &database).map_err(|_| ShareCode::Forbidden)?;
    store.set_share(name);
    Ok(store)
}

#[cfg(test)]
pub(super) fn backdate_parked_stages(state_dir: &Path, name: &str) {
    let key = state_dir
        .join("share")
        .join(format!("{name}.db"))
        .to_string_lossy()
        .into_owned();
    let mut pool = pool()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(store) = pool.get_mut(&key) {
        store.backdate_stages();
    }
}

/// First chunks wait here after the temp file exists and before the cap insert.
#[cfg(test)]
pub(super) fn wait_stage_cap_gate() {
    let gate = STAGE_CAP_GATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if let Some(gate) = gate {
        gate.wait();
    }
}

#[cfg(test)]
pub(super) fn arm_stage_cap_gate(parties: usize) {
    let gate = std::sync::Arc::new(std::sync::Barrier::new(parties));
    *STAGE_CAP_GATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(gate);
}

#[cfg(test)]
pub(super) fn clear_stage_cap_gate() {
    *STAGE_CAP_GATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
}

#[cfg(test)]
static STAGE_CAP_GATE: std::sync::Mutex<Option<std::sync::Arc<std::sync::Barrier>>> =
    std::sync::Mutex::new(None);

/// Both writers wait here when a quota test has armed the gate.
#[cfg(test)]
pub(super) fn wait_stage_quota_gate() {
    let gate = STAGE_QUOTA_GATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if let Some(gate) = gate {
        gate.wait();
    }
}

#[cfg(test)]
pub(super) fn arm_stage_quota_gate(parties: usize) {
    let gate = std::sync::Arc::new(std::sync::Barrier::new(parties));
    *STAGE_QUOTA_GATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(gate);
}

#[cfg(test)]
pub(super) fn clear_stage_quota_gate() {
    *STAGE_QUOTA_GATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
}

#[cfg(test)]
static STAGE_QUOTA_GATE: std::sync::Mutex<Option<std::sync::Arc<std::sync::Barrier>>> =
    std::sync::Mutex::new(None);

/// Take the parked store, as a feed wait does, so a test can overlap a chunk.
#[cfg(test)]
pub(in crate::share) fn take_pooled(state_dir: &Path, name: &str) -> Option<ShareStore> {
    let key = state_dir
        .join("share")
        .join(format!("{name}.db"))
        .to_string_lossy()
        .into_owned();
    pool()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&key)
}

fn park(store: ShareStore) {
    let key = store.key().to_owned();
    let mut pool = pool()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if pool.contains_key(&key) {
        return;
    }
    pool.insert(key, store);
}

fn pool() -> &'static std::sync::Mutex<std::collections::HashMap<String, ShareStore>> {
    static POOL: std::sync::LazyLock<
        std::sync::Mutex<std::collections::HashMap<String, ShareStore>>,
    > = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    &POOL
}

/// Returns a store to the pool when a wait ends or the future is dropped.
#[derive(Default)]
struct Pooled {
    store: Option<ShareStore>,
}

impl Pooled {
    const fn is_none(&self) -> bool {
        self.store.is_none()
    }

    const fn take(&mut self) -> Option<ShareStore> {
        self.store.take()
    }

    fn put(&mut self, store: ShareStore) {
        self.store = Some(store);
    }
}

impl Drop for Pooled {
    fn drop(&mut self) {
        if let Some(store) = self.store.take() {
            park(store);
        }
    }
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
        | ShareRequest::Edit { .. }
        | ShareRequest::Rm { .. }
        | ShareRequest::Restore { .. }
        | ShareRequest::Mv { .. }
        | ShareRequest::Grep { .. }
        | ShareRequest::Changes { .. } => ShareAnswer::Error {
            code: ShareCode::NotFound,
            detail: None,
            current_rev: None,
            current_sha: None,
        },
    })
}

const fn pending(answer: &ShareAnswer) -> bool {
    matches!(answer, ShareAnswer::Changes { changes, .. } if changes.is_empty())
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
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod rail_gate_tests;

pub(crate) fn share_with_door(
    door: &crate::hub::adopt::share::ShareDoor,
    state_dir: &Path,
    name: &str,
    request: ShareRequest,
    actor: &str,
) -> CommandResult {
    match door.share_cfg() {
        Ok(cfg) => handle(&cfg, state_dir, name, request, actor),
        Err(message) => CommandResult::error(ErrorCode::Unavailable, message),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod live_cfg_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod quota_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod exclude_fault_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod exclude_fault_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod slash_ops_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
