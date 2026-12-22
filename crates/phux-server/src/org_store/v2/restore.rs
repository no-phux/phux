//! Putting a backup in the store's place.
//!
//! Copying one over the store does not work: the write-ahead file of the old
//! store is still beside it, and belongs to that one.

use std::fs::{File, OpenOptions};
use std::io::ErrorKind;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use phux_core::Stamp;
use phux_core::block::HostKey;

use super::Store;
use super::error::Error;
use super::error::{NEEDS, space_left};
use super::log::beside;
use super::read::Meta;
use super::schema::{self, Found, Lock};
use super::table::Shape;

/// What stands beside a store and is part of it.
const PARTS: [&str; 4] = ["", "-wal", "-shm", "-journal"];

/// Whose store a backup may be of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whose {
    /// This host's. Another's is refused, as far as the store it replaces
    /// can still tell.
    ThisHost,
    /// Anyone's: a person said so.
    Any,
}

impl Store {
    /// Put `backup` ([`Store::snapshot`], [`super::backups`]) in the place of
    /// whatever is at `path`, damaged or not. No server may be using it.
    ///
    /// The backup is copied and opened first, with the write-ahead file it may
    /// have beside it, and is itself left alone. Then every file of the old
    /// store is copied to a name with `.replaced-` and a number, before
    /// anything is taken away. Stopped at any moment, `path` has the old
    /// store, says that it is damaged or lost its log, or has the backup; it
    /// is never empty where a store was.
    ///
    /// The store that comes of it gives out no number and no generation that
    /// was given out after the backup was taken.
    ///
    /// Returns where the old files are now. Nothing deletes them, and the
    /// first of them, given to this, undoes it.
    ///
    /// # Errors
    ///
    /// [`Error::BadBackup`], [`Error::OtherHost`] and [`Error::Full`] when
    /// nothing was changed. Any other [`Error`]: the old files are where they
    /// were or under their other names.
    pub fn restore(
        path: &Path,
        backup: &Path,
        whose: Whose,
        now: Stamp,
    ) -> Result<Vec<PathBuf>, Error> {
        put_back(path, backup, whose, now, &mut || true).map_err(|error| error.at(path))
    }
}

/// [`Store::restore`], which goes on only while `go_on` says so.
fn put_back(
    path: &Path,
    backup: &Path,
    whose: Whose,
    now: Stamp,
    go_on: &mut dyn FnMut() -> bool,
) -> Result<Vec<PathBuf>, Error> {
    schema::check_place(path)?;
    let _lock = Lock::take(path)?;
    let ready = beside(path, "-restoring");
    clear_all(&ready)?;
    // The backup twice, because folding its log in writes that again, and the
    // old store once more.
    let needs = size(backup) * 2 + size(path) + NEEDS;
    if space_left(path).is_some_and(|left| left < needs) {
        return Err(Error::Full(path.to_path_buf()));
    }
    let host = match prepare(path, backup, &ready, now) {
        Ok(host) => host,
        Err(error) => {
            clear_all(&ready)?;
            return Err(match error.at(&ready) {
                Error::Full(_) => Error::Full(path.to_path_buf()),
                error => Error::BadBackup {
                    backup: backup.to_path_buf(),
                    why: plainly(error),
                },
            });
        }
    };
    if whose == Whose::ThisHost && host_of(path).is_some_and(|old| old != host) {
        clear_all(&ready)?;
        return Err(Error::OtherHost(backup.to_path_buf()));
    }
    let aside = free_name(path, now);
    let mut kept = Vec::new();
    for part in PARTS {
        let to = beside(&aside, part);
        if !go_on() {
            continue;
        }
        match keep(&beside(path, part), &to) {
            Ok(true) => kept.push(to),
            Ok(false) => {}
            Err(error) => {
                kept.push(to);
                kept.iter().try_for_each(|half| remove(half))?;
                clear_all(&ready)?;
                return Err(error);
            }
        }
    }
    sync_dir(path)?;
    // The log goes before the store it belongs to: beside the backup SQLite
    // would read it into that.
    for part in &PARTS[1..] {
        if go_on() {
            remove(&beside(path, part))?;
        }
    }
    sync_dir(path)?;
    if go_on() {
        std::fs::rename(&ready, path)?;
        sync_dir(path)?;
        clear(&ready)?;
    }
    Ok(kept)
}

/// A copy of the backup that is known to open, in one file. Whose it is.
fn prepare(path: &Path, backup: &Path, ready: &Path, now: Stamp) -> Result<HostKey, Error> {
    if path.exists() && backup.canonicalize()? == path.canonicalize()? {
        return Err(Error::Exists(path.to_path_buf()));
    }
    copy_new(backup, ready)?;
    // A snapshot has none. A store that was put aside may have all it did
    // last in there.
    keep(&beside(backup, "-wal"), &beside(ready, "-wal"))?;
    let opened = Store::read_as(ready, now, true)?;
    let host = opened.model.host();
    drop(opened);
    // Closing folded its log in.
    if beside(ready, "-wal").exists() {
        return Err(Error::damaged("its log could not be folded in".to_owned()));
    }
    File::open(ready)?.sync_all()?;
    Ok(host)
}

/// Whose store is at `path`, if it can still tell. Leaves no trace.
fn host_of(path: &Path) -> Option<HostKey> {
    if schema::find(path).ok()? != Found::Ours {
        return None;
    }
    let made = ["-wal", "-shm"].map(|part| beside(path, part));
    let made = made.map(|file| (!file.exists()).then_some(file));
    let read = || -> Result<HostKey, Error> {
        let conn = schema::connect(path)?;
        let meta = Meta::read(&conn, &Shape::read(&conn)?)?;
        Ok(HostKey::from_bytes(meta.fixed("host")?))
    };
    let host = read().ok();
    for file in made.into_iter().flatten() {
        drop(remove(&file));
    }
    host
}

/// What a store takes, its log included.
fn size(path: &Path) -> u64 {
    let parts = PARTS.map(|part| beside(path, part).metadata().map_or(0, |file| file.len()));
    parts.iter().sum()
}

/// The reason without what is said about the copy's own backups.
fn plainly(error: Error) -> String {
    match error {
        Error::Damaged { why, .. } => format!("it is damaged: {why}"),
        Error::NotOurs(_) | Error::Missing(_) => "it is not a 2.0 store".to_owned(),
        Error::Exists(_) => "it is the store itself".to_owned(),
        other => other.to_string(),
    }
}

/// `path` with an end that no file here has yet.
fn free_name(path: &Path, now: Stamp) -> PathBuf {
    let mut number = now.as_millis();
    loop {
        let name = beside(path, &format!(".replaced-{number}"));
        let taken = |part: &&str| beside(&name, part).symlink_metadata().is_ok();
        if !PARTS.iter().any(taken) {
            return name;
        }
        number += 1;
    }
}

/// Copy a file, if there is one. A second name for the same file would not
/// do: whoever opens the store after a restore that was cut short writes to
/// it.
fn keep(from: &Path, to: &Path) -> Result<bool, Error> {
    match copy_new(from, to) {
        Err(Error::Io(error)) if error.kind() == ErrorKind::NotFound => Ok(false),
        copied => copied.map(|()| true),
    }
}

fn copy_new(from: &Path, to: &Path) -> Result<(), Error> {
    let mut from = File::open(from)?;
    // It holds launch environments.
    let mut to = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(to)?;
    std::io::copy(&mut from, &mut to)?;
    to.sync_all()?;
    Ok(())
}

/// Remove the copy and what belongs to it.
fn clear(ready: &Path) -> Result<(), Error> {
    PARTS
        .iter()
        .chain(&[".lock"])
        .try_for_each(|part| remove(&beside(ready, part)))
}

/// Remove everything an earlier try left of its copy, a damaged log it set
/// aside too.
fn clear_all(ready: &Path) -> Result<(), Error> {
    let (Some(dir), Some(name)) = (ready.parent(), ready.file_name()) else {
        return Ok(());
    };
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?.path();
        let file = entry.file_name().unwrap_or_default().as_encoded_bytes();
        if file.starts_with(name.as_encoded_bytes()) {
            remove(&entry)?;
        }
    }
    Ok(())
}

fn remove(path: &Path) -> Result<(), Error> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

fn sync_dir(path: &Path) -> Result<(), Error> {
    if let Some(dir) = path.parent() {
        File::open(dir)?.sync_all()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
