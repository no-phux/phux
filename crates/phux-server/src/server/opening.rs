//! Opening the store when a server starts.
//!
//! One server writes a store, the one that has its lock. A server that becomes
//! another program leaves the lock open for it, so it is free at no moment:
//! nobody comes between, and it does not matter who else has a copy. To unlock it
//! first would do neither. A server that starts just then would settle runs
//! that go on, and when the change fails the old one has no store to go back to.

use std::path::Path;
use std::time::{Duration, Instant};

use phux_core::Stamp;

use super::{Again, came, copies};
use crate::org_store::v2::{self, Store};

/// How long a program that is just starting may keep a copy of the store's lock.
const FREE_WITHIN: Duration = Duration::from_secs(20);

/// The store at `path`, as the server before left it, or as any that starts
/// finds it.
pub(super) fn open(
    path: &Path,
    again: Option<&Again>,
    follows: bool,
    now: Stamp,
) -> Result<v2::Opened, v2::Error> {
    if let Some(held) = again.and_then(Again::store_lock) {
        match Store::go_on(path, held, now) {
            Ok(opened) => return Ok(opened),
            Err(why) => tracing::warn!(%why, "the store is opened anew"),
        }
    }
    let goes_on = again.is_some_and(Again::goes_on);
    open_free(path, goes_on, || open_or_make(path, follows, now))
}

/// The store, made if there is none: with what the 1.x server has, if this one
/// `follows` it.
pub(super) fn open_or_make(
    path: &Path,
    follows: bool,
    now: Stamp,
) -> Result<v2::Opened, v2::Error> {
    match Store::open(path, now) {
        Err(v2::Error::Missing(_) | v2::Error::Unfinished(_)) => {
            let came = follows.then(|| came::bring(path, now)).flatten();
            drop(came.map_or_else(|| Store::create(path, &copies::first(now), now), Ok)?);
            Store::open(path, now)
        }
        opened => opened,
    }
}

/// Try until the store is free, if this server `goes_on`. The one before it may be too old to
/// hand its lock over. It had the store in this process, but whatever that was just starting has
/// a copy of the lock until it runs its own program. Not to wait would end everything that runs
/// here.
fn open_free(
    path: &Path,
    goes_on: bool,
    open: impl Fn() -> Result<v2::Opened, v2::Error>,
) -> Result<v2::Opened, v2::Error> {
    let end = Instant::now() + FREE_WITHIN;
    loop {
        match open() {
            Err(v2::Error::InUse(_)) if goes_on && Instant::now() < end => {
                tracing::debug!(store = %path.display(), "the store is still held");
                std::thread::sleep(Duration::from_millis(5));
            }
            opened => return opened,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs::File;

    use super::*;

    type Tested = Result<(), Box<dyn std::error::Error>>;

    /// A server from before the lock was handed over leaves it to whatever it
    /// was just starting.
    #[test]
    fn one_that_goes_on_waits_for_a_copy_of_the_lock() -> Tested {
        let home = tempfile::tempdir()?;
        let path = home.path().join("v2.sqlite3");
        drop(open_or_make(&path, false, Stamp(1))?);
        let lock = File::open(home.path().join("v2.sqlite3.lock"))?;
        lock.try_lock()?;
        let open = || open_or_make(&path, false, Stamp(2));
        let refused = open_free(&path, false, open);
        assert!(matches!(refused, Err(v2::Error::InUse(_))), "{refused:?}");
        let lock = Cell::new(Some(lock));
        // It is let go of only once it was in the way.
        open_free(&path, true, || open().inspect_err(|_| drop(lock.take())))?;
        assert!(lock.take().is_none());
        Ok(())
    }
}
