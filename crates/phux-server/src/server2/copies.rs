//! The way back from a store that can't be used: a copy of it each day, and
//! what a person can put in its place.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use phux_core::Stamp;
use phux_core::block::{HostKey, Model};
use phux_core::{FreshKeys as _, SessionKey};
use phux_work::snapshot::SnapshotError;
use tokio_util::sync::CancellationToken;

use super::Error;
use super::place::STORE;
use crate::org_store::v2::{
    Restored, Seed, Store, Whose, backups, copy_each_day, is_kept_up, set_aside,
};
use crate::state::{OsKeys, now_stamp};

/// How often it is looked whether a copy is due.
const LOOK: Duration = Duration::from_hours(1);
/// How soon after one that failed because the store was written meanwhile. It
/// doubles each time, up to [`LOOK`]. A server that starts writes a lot.
const AGAIN: Duration = Duration::from_secs(1);

/// Copy the store each day, for as long as the server runs. It is off this
/// thread, and one that fails is no reason to stop.
///
/// A store that `is_new` has nothing to lose yet, and its first copy would
/// stand for the whole day.
pub(super) fn keep(path: PathBuf, is_new: bool, stop: CancellationToken) {
    let first = if is_new { LOOK } else { Duration::ZERO };
    let is_late = {
        let path = path.clone();
        move || !is_kept_up(&path, SystemTime::now())
    };
    let copies = copying(first, is_late, move || {
        copy_each_day(&path, SystemTime::now())
    });
    tokio::task::spawn_local(async move {
        tokio::select! {
            () = stop.cancelled() => {}
            () = copies => {}
        }
    });
}

async fn copying(
    first: Duration,
    is_late: impl Fn() -> bool,
    copy: impl Fn() -> Result<Option<PathBuf>, SnapshotError> + Clone + Send + 'static,
) {
    let (mut wait, mut again) = (first, AGAIN);
    loop {
        tokio::time::sleep(wait).await;
        let made = tokio::task::spawn_blocking(copy.clone()).await;
        if matches!(made, Ok(Err(SnapshotError::Changing))) {
            wait = again;
            again = LOOK.min(again * 2);
            // It is quieter while there is hope, but not for ever.
            if wait < LOOK || !is_late() {
                continue;
            }
        }
        (wait, again) = (LOOK, AGAIN);
        match made {
            Ok(Ok(Some(copy))) => tracing::info!(copy = %copy.display(), "copied the store"),
            Ok(Ok(None)) => {}
            Ok(Err(why)) => tracing::warn!(%why, "the store has no copy of today"),
            Err(why) => tracing::warn!(%why, "the store has no copy of today"),
        }
    }
}

/// The copies of the store of the server in `dir`, the newest first.
#[must_use]
pub fn copies(dir: &Path) -> Vec<PathBuf> {
    backups(&dir.join(STORE))
}

/// Put `copy` in the place of the store of the server in `dir`.
///
/// The server must not run. The old files stay, under other names. A person
/// who names the copy (`is_named`) may take one of another host, or of this
/// one before it began anew.
///
/// # Errors
///
/// [`enum@Error`]; the old files are where they were or under those names.
pub fn restore(dir: &Path, copy: &Path, is_named: bool) -> Result<Restored, Error> {
    let whose = if is_named {
        Whose::Any
    } else {
        Whose::ThisHost
    };
    let path = dir.join(STORE);
    let done = Store::restore(&path, copy, whose, now_stamp())?;
    set_aside(&path);
    Ok(done)
}

/// Have the server in `dir`, which must not run, begin as on its first day.
/// Where the files of its old store are now.
///
/// # Errors
///
/// As [`restore`].
pub fn begin_anew(dir: &Path) -> Result<Vec<PathBuf>, Error> {
    let (path, now) = (dir.join(STORE), now_stamp());
    let kept = Store::begin_anew(&path, &first(now), now)?;
    set_aside(&path);
    Ok(kept)
}

/// What a server that never ran has on record.
pub(super) fn first(now: Stamp) -> Seed {
    let mut keys = OsKeys;
    let host = HostKey::from_bytes(keys.fresh());
    let intake = SessionKey::from_bytes(keys.fresh());
    Seed::new(Model::new(host, intake, now).into_rows())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    use phux_work::snapshot::SnapshotError;
    use tokio::sync::Notify;
    use tokio::time::Instant;

    use super::copying;

    /// Five tries fell into what a start writes, and the first copy of the day
    /// came an hour late.
    #[tokio::test(start_paused = true)]
    async fn a_store_that_was_written_meanwhile_is_copied_soon_after() {
        let (tries, is_made) = (Arc::new(AtomicU32::new(0)), Arc::new(Notify::new()));
        let makes = is_made.clone();
        let copy = move || {
            if tries.fetch_add(1, Ordering::Relaxed) < 3 {
                return Err(SnapshotError::Changing);
            }
            makes.notify_one();
            Ok(Some(PathBuf::from("copy")))
        };
        let begun = Instant::now();
        tokio::select! {
            () = copying(Duration::ZERO, || false, copy) => {}
            () = is_made.notified() => {}
        }
        assert!(
            begun.elapsed() < Duration::from_mins(1),
            "{:?}",
            begun.elapsed()
        );
    }
}
