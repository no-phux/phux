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

use super::creators::{self, FLOOR};
use super::error::Error;
use super::error::{NEEDS, space_left};
use super::log::{self, beside};
use super::open::Behind;
use super::read::Meta;
use super::schema::{self, Found, Lock};
use super::table::Shape;
use super::{Seed, Store};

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

/// What a restore did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restored {
    /// Where the files of the store it replaced are now. Nothing deletes
    /// them, and the first of them, given to [`Store::restore`], undoes it.
    pub kept: Vec<PathBuf>,
    /// Whether the store it replaced could be read whole. Then no number and
    /// no generation it gave out is ever given out again.
    ///
    /// Otherwise nobody can say how far it had come. The store skips a
    /// million numbers and 2^44 generations past the highest that is known
    /// from the backup and the stores kept from earlier restores, which is
    /// more than it can plausibly have given out, and no proof. Tell the
    /// person: an old link or a note with a block's number could in the end
    /// mean another block.
    pub is_certain: bool,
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
    /// The store that comes of it goes on past every number and generation
    /// the replaced one gave out, as far as that can be read
    /// ([`Restored::is_certain`]). It looks for them in the backup, in the
    /// store it replaces and in every one that was replaced before.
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
    ) -> Result<Restored, Error> {
        let with = With::Backup(backup, whose);
        put_in_place(path, with, now, &mut || true).map_err(|error| error.at(path))
    }

    /// Put a new store with `seed` in the place of whatever is at `path`,
    /// as [`Self::restore`] does a backup. It is another host's: what is
    /// known elsewhere of this one's blocks does not reach the new ones.
    /// Where the files of the old one are now.
    ///
    /// # Errors
    ///
    /// Any [`Error`]: the old files are where they were or under their other
    /// names.
    pub fn begin_anew(path: &Path, seed: &Seed, now: Stamp) -> Result<Vec<PathBuf>, Error> {
        let done = put_in_place(path, With::New(seed), now, &mut || true);
        Ok(done.map_err(|error| error.at(path))?.kept)
    }
}

/// What takes a store's place.
#[derive(Clone, Copy)]
enum With<'a> {
    Backup(&'a Path, Whose),
    New(&'a Seed),
}

/// [`Store::restore`] and [`Store::begin_anew`], which go on only while
/// `go_on` says so.
fn put_in_place(
    path: &Path,
    with: With<'_>,
    now: Stamp,
    go_on: &mut dyn FnMut() -> bool,
) -> Result<Restored, Error> {
    schema::check_place(path)?;
    let _lock = Lock::take(path)?;
    let ready = beside(path, "-restoring");
    if let With::Backup(backup, _) = with
        && is_left_over(backup, &ready)
    {
        return Err(Error::BadBackup {
            backup: backup.to_path_buf(),
            why: "it is what a restore that was cut short left, and may be half of one".to_owned(),
        });
    }
    clear_all(&ready)?;
    // The backup twice, because folding its log in writes that again, and the
    // old store once more.
    let new = match with {
        With::Backup(backup, _) => size(backup) * 2,
        With::New(_) => 0,
    };
    let needs = new + size(path) + NEEDS;
    if space_left(path).is_some_and(|left| left < needs) {
        return Err(Error::Full(path.to_path_buf()));
    }
    let old = look_at(path);
    let made = match with {
        With::Backup(backup, whose) => {
            let old = old.as_ref();
            from_backup(path, backup, whose, old, &ready, now)
        }
        With::New(seed) => Store::make(&ready, seed, now).map(drop),
    };
    if let Err(error) = made {
        clear_all(&ready)?;
        return Err(match error {
            Error::Full(_) => Error::Full(path.to_path_buf()),
            error => error,
        });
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
    Ok(Restored {
        kept,
        is_certain: old.is_some_and(|old| old.is_whole),
    })
}

/// Make `ready` from the backup, if it may take the place of `old`.
fn from_backup(
    path: &Path,
    backup: &Path,
    whose: Whose,
    old: Option<&Old>,
    ready: &Path,
    now: Stamp,
) -> Result<(), Error> {
    let behind = go_on_from(path, old);
    let host = prepare(path, backup, ready, &behind, now);
    let host = host.map_err(|error| match error.at(ready) {
        Error::Full(at) => Error::Full(at),
        error => Error::BadBackup {
            backup: backup.to_path_buf(),
            why: plainly(error),
        },
    })?;
    if whose == Whose::ThisHost && old.is_some_and(|old| old.host != host) {
        return Err(Error::OtherHost(backup.to_path_buf()));
    }
    Ok(())
}

/// A copy of the backup that is known to open, in one file. Whose it is.
fn prepare(
    path: &Path,
    backup: &Path,
    ready: &Path,
    behind: &Behind,
    now: Stamp,
) -> Result<HostKey, Error> {
    if path.exists() && backup.canonicalize()? == path.canonicalize()? {
        return Err(Error::Exists(path.to_path_buf()));
    }
    copy_new(backup, ready)?;
    // A snapshot has none. A store that was put aside may have all it did
    // last in there.
    keep(&beside(backup, "-wal"), &beside(ready, "-wal"))?;
    let opened = Store::read_as(ready, now, Some(behind), None)?;
    let host = opened.model.host();
    drop(opened);
    // Closing folded its log in.
    if beside(ready, "-wal").exists() {
        return Err(Error::damaged("its log could not be folded in".to_owned()));
    }
    File::open(ready)?.sync_all()?;
    Ok(host)
}

/// What a store can still say of itself.
struct Old {
    host: HostKey,
    next_alias: u32,
    generation: u64,
    /// Whether nothing it may have given out is missing here.
    is_whole: bool,
}

/// Look at the store at `path`, and leave no trace.
fn look_at(path: &Path) -> Option<Old> {
    if schema::find(path).ok()? != Found::Ours {
        return None;
    }
    let made = ["-wal", "-shm"].map(|part| beside(path, part));
    let made = made.map(|file| (!file.exists()).then_some(file));
    let read = || -> Result<Old, Error> {
        let log = log::read(path)?;
        let conn = schema::connect(path)?;
        let shape = Shape::read(&conn)?;
        let meta = Meta::read(&conn, &shape)?;
        let floor = meta.get(FLOOR).and_then(|floor| floor.try_into().ok());
        let (generation, are_whole) = creators::given_out(&conn, &shape)?;
        Ok(Old {
            host: HostKey::from_bytes(meta.fixed("host")?),
            next_alias: u32::from_be_bytes(meta.fixed("next_alias")?),
            generation: generation.max(floor.map_or(0, u64::from_be_bytes)),
            is_whole: are_whole && !super::open::is_log_lost(log, &meta),
        })
    };
    let old = read().ok();
    for file in made.into_iter().flatten() {
        drop(remove(&file));
    }
    old
}

/// Where the restored store goes on: past what the store it replaces gave
/// out, and past all that were replaced before.
fn go_on_from(path: &Path, old: Option<&Old>) -> Behind {
    let mut behind = Behind::default();
    if !old.is_some_and(|old| old.is_whole) {
        // It may itself be one that skipped ahead, after its backup and
        // before anyone kept a copy. So this skips further than several of
        // those together.
        behind.skip_aliases = UNREAD_ALIASES;
        behind.skip_generations = UNREAD_GENERATIONS;
    }
    let earlier: Vec<_> = replaced(path).iter().filter_map(|at| look_at(at)).collect();
    for old in old.into_iter().chain(&earlier) {
        behind.next_alias = behind.next_alias.max(old.next_alias);
        behind.generation = behind.generation.max(old.generation);
    }
    behind
}

/// How far to go on past the last known number when a store that nobody can
/// read is replaced.
const UNREAD_ALIASES: u32 = 1_000_000;
const UNREAD_GENERATIONS: u64 = 1 << 44;

/// The stores earlier restores put aside.
fn replaced(path: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Vec::new();
    };
    let start = [name.as_encoded_bytes(), b".replaced-"].concat();
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let files = entries.map(|entry| entry.path()).filter(|at| {
        let file = at.file_name().unwrap_or_default().as_encoded_bytes();
        let number = file.strip_prefix(start.as_slice());
        number.is_some_and(|number| number.iter().all(u8::is_ascii_digit))
    });
    files.collect()
}

/// Whether `file` is a copy that a restore is made in, which is cleared
/// before anything else happens.
fn is_left_over(file: &Path, ready: &Path) -> bool {
    let dir = |file: &Path| file.parent().and_then(|dir| dir.canonicalize().ok());
    let name = |file: &Path| file.file_name().unwrap_or_default().to_owned();
    let is_named = name(file)
        .as_encoded_bytes()
        .starts_with(name(ready).as_encoded_bytes());
    is_named && dir(file) == dir(ready)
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
