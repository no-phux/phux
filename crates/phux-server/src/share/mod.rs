//! Named folders the server serves (`docs/share.md`).
//!
//! On unless `[share] enabled` is false. A `SHARE` command then reads,
//! writes, edits, moves, lists, removes, or searches a file in one
//! configured folder. The server holds one directory descriptor and one
//! database connection per share. With no `[[share.entries]]` it lists
//! nothing and does not create a store.

mod cas;
mod db;
mod grep;
mod store;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use phux_protocol::share::{ShareAnswer, ShareCode, ShareRequest};
use phux_protocol::wire::frame::{CommandResult, CommandValue, ErrorCode};

use store::ShareStore;

/// Open share folders for one server. A command reuses the folder it
/// opened on first use.
#[derive(Clone, Debug, Default)]
pub(crate) struct ShareHub {
    inner: Arc<Mutex<HashMap<String, Slot>>>,
    #[cfg(test)]
    opens: Arc<AtomicU64>,
}

#[derive(Debug)]
struct Slot {
    root: PathBuf,
    store: Arc<ShareStore>,
}

impl ShareHub {
    /// How many shares this hub has opened.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn opens(&self) -> u64 {
        self.opens.load(Ordering::Relaxed)
    }

    fn store_for(&self, name: &str, root: &Path, state_dir: &Path) -> Result<Arc<ShareStore>, ()> {
        if let Some(store) = self.cached(name, root) {
            return Ok(store);
        }
        let database = state_dir.join("share").join(format!("{name}.db"));
        let store = Arc::new(ShareStore::open(root, &database).map_err(|_| ())?);
        {
            let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(slot) = guard.get(name)
                && slot.root == root
            {
                return Ok(Arc::clone(&slot.store));
            }
            guard.insert(
                name.to_owned(),
                Slot {
                    root: root.to_path_buf(),
                    store: Arc::clone(&store),
                },
            );
        }
        #[cfg(test)]
        self.opens.fetch_add(1, Ordering::Relaxed);
        Ok(store)
    }

    fn cached(&self, name: &str, root: &Path) -> Option<Arc<ShareStore>> {
        let guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        guard
            .get(name)
            .and_then(|slot| (slot.root == root).then(|| Arc::clone(&slot.store)))
    }
}

/// Run one `SHARE` command.
///
/// `enabled` false answers [`ErrorCode::Unavailable`] and does not open a
/// folder. Anything else is a JSON [`ShareAnswer`]. `credential` is the
/// caller's credential id, `owner` on the owner's socket, or `anonymous`.
#[must_use]
pub(crate) fn handle(
    hub: &ShareHub,
    enabled: bool,
    entries: &[phux_config::ShareEntry],
    state_dir: &Path,
    name: &str,
    credential: &str,
    request: ShareRequest,
) -> CommandResult {
    if !enabled {
        return CommandResult::error(
            ErrorCode::Unavailable,
            "share is off: set [share] enabled = true",
        );
    }
    // No configured folder: expose nothing, and do not create a store.
    if entries.is_empty() {
        return match request {
            ShareRequest::Ls { prefix } => json(&ShareAnswer::Ls {
                prefix,
                entries: Vec::new(),
            }),
            ShareRequest::Read { .. }
            | ShareRequest::Write { .. }
            | ShareRequest::Edit { .. }
            | ShareRequest::Rm { .. }
            | ShareRequest::Mv { .. }
            | ShareRequest::Grep { .. } => json(&refused(ShareCode::NotFound)),
        };
    }
    let Some(entry) = entries.iter().find(|entry| entry.name == name) else {
        return json(&refused(ShareCode::NotFound));
    };
    let Ok(root) = phux_config::resolve_share_root(&entry.path) else {
        return json(&refused(ShareCode::InvalidPath));
    };
    let Ok(store) = hub.store_for(name, &root, state_dir) else {
        return json(&refused(ShareCode::Forbidden));
    };
    json(&store.perform(name, credential, request))
}

const fn refused(code: ShareCode) -> ShareAnswer {
    ShareAnswer::Error {
        code,
        current_rev: None,
        current_sha: None,
    }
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
mod tests;
