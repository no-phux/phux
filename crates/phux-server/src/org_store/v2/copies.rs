//! The copies a server makes of its store by itself.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use phux_work::snapshot::{SnapshotError, clear_stale_partials, snapshot, snapshot_dir};

use super::backups;

/// How the names of these begin. No other copy is ever taken away.
const LABEL: &str = "day";
/// How many of them stay.
const KEPT: usize = 3;
/// How old the newest gets before there is another.
const EVERY: Duration = Duration::from_hours(24);

/// Copy the store at `path`, unless that was done within a day, and take the
/// oldest of these copies away. Whoever holds the store may go on writing.
///
/// Only the server that holds the store may call this, and once at a time.
///
/// # Errors
///
/// [`SnapshotError`]; every copy there was is still there.
pub fn copy_each_day(path: &Path, now: SystemTime) -> Result<Option<PathBuf>, SnapshotError> {
    let before: Vec<_> = backups(path)
        .into_iter()
        .filter(|at| is_daily(at))
        .collect();
    if before.iter().any(|at| is_of_this_day(at, now)) {
        return Ok(None);
    }
    let dir = snapshot_dir(path);
    // What a server that was killed left half made.
    clear_stale_partials(&dir);
    let made = snapshot(path, &dir, LABEL)?;
    for old in before.iter().skip(KEPT - 1) {
        if let Err(why) = std::fs::remove_file(old) {
            tracing::warn!(copy = %old.display(), %why, "an old copy of the store stays");
        }
    }
    Ok(Some(made))
}

fn is_daily(copy: &Path) -> bool {
    let name = copy.file_name().unwrap_or_default().as_encoded_bytes();
    let rest = name.strip_prefix(LABEL.as_bytes());
    rest.is_some_and(|rest| rest.starts_with(b"-"))
}

/// Within a day either way: a clock that was wrong must not stop the copies.
fn is_of_this_day(copy: &Path, now: SystemTime) -> bool {
    let made = copy.metadata().and_then(|file| file.modified());
    made.is_ok_and(|made| {
        let age = now.duration_since(made);
        age.unwrap_or_else(|ahead| ahead.duration()) < EVERY
    })
}

#[cfg(test)]
mod tests;
