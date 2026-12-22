//! Putting a backup in the store's place.
//!
//! Copying one over the store does not work: the write-ahead file of the old
//! store is still beside it, and belongs to that one.

use std::fs::{File, OpenOptions};
use std::io::ErrorKind;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use phux_core::Stamp;

use super::Store;
use super::error::Error;
use super::log::beside;
use super::schema::{self, Lock};

/// What stands beside a store and is part of it.
const PARTS: [&str; 4] = ["", "-wal", "-shm", "-journal"];

impl Store {
    /// Put `backup` ([`Store::snapshot`], [`super::backups`]) in the place of
    /// whatever is at `path`, damaged or not. No server may be using it.
    ///
    /// The backup is copied and opened first, and is itself left alone. Then
    /// every file of the old store gets a second name, `.replaced-` and a
    /// number, before anything is taken away. Stopped at any moment, `path`
    /// has the old store, says that it is damaged or lost its log, or has the
    /// backup; it is never empty where a store was.
    ///
    /// Returns where the old files are now. Nothing deletes them.
    ///
    /// # Errors
    ///
    /// [`Error::BadBackup`] when the backup does not open; nothing was
    /// changed. Any other [`Error`]: the old files are where they were or
    /// under their second names.
    pub fn restore(path: &Path, backup: &Path, now: Stamp) -> Result<Vec<PathBuf>, Error> {
        put_back(path, backup, now, &mut || true).map_err(|error| error.at(path))
    }
}

/// [`Store::restore`], which goes on only while `go_on` says so.
fn put_back(
    path: &Path,
    backup: &Path,
    now: Stamp,
    go_on: &mut dyn FnMut() -> bool,
) -> Result<Vec<PathBuf>, Error> {
    schema::check_place(path)?;
    let _lock = Lock::take(path)?;
    let ready = beside(path, "-restoring");
    clear(&ready)?;
    if let Err(error) = prepare(path, backup, &ready, now) {
        clear(&ready)?;
        return Err(match error.at(&ready) {
            Error::Full(_) => Error::Full(path.to_path_buf()),
            error => Error::BadBackup {
                backup: backup.to_path_buf(),
                why: plainly(error),
            },
        });
    }
    let aside = free_name(path, now);
    let mut kept = Vec::new();
    for part in PARTS {
        let to = beside(&aside, part);
        if go_on() && keep(&beside(path, part), &to)? {
            kept.push(to);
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

/// A copy of the backup that is known to open, in one file.
fn prepare(path: &Path, backup: &Path, ready: &Path, now: Stamp) -> Result<(), Error> {
    let mut from = File::open(backup)?;
    if path.exists() && backup.canonicalize()? == path.canonicalize()? {
        return Err(Error::Exists(path.to_path_buf()));
    }
    // It holds launch environments.
    let mut to = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(ready)?;
    std::io::copy(&mut from, &mut to)?;
    to.sync_all()?;
    drop(Store::read(ready, now)?);
    // Closing folded its log in.
    if beside(ready, "-wal").exists() {
        return Err(Error::damaged("its log could not be folded in".to_owned()));
    }
    File::open(ready)?.sync_all()?;
    Ok(())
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

/// Give a file a second name. Whether there is one.
fn keep(from: &Path, to: &Path) -> Result<bool, Error> {
    match std::fs::hard_link(from, to) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Err(error.into()),
        // Not every filesystem has second names.
        Err(_) => {
            std::fs::copy(from, to)?;
            File::open(to)?.sync_all()?;
            Ok(true)
        }
    }
}

/// Remove what an earlier try left of its copy.
fn clear(ready: &Path) -> Result<(), Error> {
    PARTS
        .iter()
        .chain(&[".lock"])
        .try_for_each(|part| remove(&beside(ready, part)))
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
