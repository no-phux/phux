//! The file: its identity, its tables, and the numbers that say who may read
//! it.

use std::fs::{File, OpenOptions};
use std::io::Read as _;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use rusqlite::config::DbConfig;
use rusqlite::{Connection, ErrorCode, OpenFlags};

use super::error::Error;
use super::log::beside;

/// What this build writes. Additions an older 2.x build may ignore raise only
/// this.
pub const FORMAT: u32 = 1;

/// The newest format this build understands completely. A file whose
/// `min_reader` is higher is refused.
pub const READS: u32 = 1;

/// The oldest reader that may open what this build writes. Raised when a
/// closed list grows (see [`phux_core::block`]).
pub const MIN_READER: u32 = 1;

/// SQLite's `application_id` of a 2.0 store: `phx2`. A 1.x store has none.
const APPLICATION: i32 = i32::from_be_bytes(*b"phx2");

/// A 1.x server refuses a `user_version` above its own, which is 1.
const USER_VERSION: i32 = 2;

pub(super) const TABLES: &str = r"
CREATE TABLE meta (k TEXT PRIMARY KEY, v BLOB NOT NULL, sum BLOB NOT NULL);
CREATE TABLE sessions (
    key BLOB PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    revision INTEGER NOT NULL,
    record TEXT NOT NULL,
    sum BLOB NOT NULL
);
CREATE TABLE tabs (
    key BLOB PRIMARY KEY,
    session BLOB NOT NULL,
    revision INTEGER NOT NULL,
    record TEXT NOT NULL,
    sum BLOB NOT NULL
);
CREATE TABLE blocks (
    key BLOB PRIMARY KEY,
    alias INTEGER NOT NULL UNIQUE,
    session BLOB NOT NULL,
    creator TEXT NOT NULL,
    flavor TEXT NOT NULL,
    run_state TEXT,
    revision INTEGER NOT NULL,
    record TEXT NOT NULL,
    sum BLOB NOT NULL
);
CREATE TABLE payloads (
    block BLOB PRIMARY KEY,
    options_format TEXT NOT NULL,
    options BLOB NOT NULL,
    saved_format TEXT,
    saved BLOB,
    sum BLOB NOT NULL
);
CREATE TABLE runs (
    block BLOB NOT NULL,
    run INTEGER NOT NULL,
    at INTEGER NOT NULL,
    record TEXT NOT NULL,
    sum BLOB NOT NULL,
    PRIMARY KEY (block, run)
);
CREATE INDEX runs_at ON runs(at);
CREATE TABLE closes (
    close BLOB PRIMARY KEY,
    asked INTEGER NOT NULL,
    until INTEGER NOT NULL,
    record TEXT NOT NULL,
    sum BLOB NOT NULL
);
CREATE TABLE owed (
    host BLOB NOT NULL,
    block BLOB NOT NULL,
    record TEXT NOT NULL,
    sum BLOB NOT NULL,
    PRIMARY KEY (host, block)
);
CREATE TABLE stops (
    block BLOB NOT NULL,
    run INTEGER NOT NULL,
    record TEXT NOT NULL,
    sum BLOB NOT NULL,
    PRIMARY KEY (block, run)
);
CREATE TABLE hosts (key BLOB PRIMARY KEY, label TEXT NOT NULL, record TEXT NOT NULL, sum BLOB NOT NULL);
CREATE TABLE externals (
    creator TEXT NOT NULL,
    external TEXT NOT NULL,
    block BLOB NOT NULL,
    closed INTEGER,
    record TEXT NOT NULL,
    sum BLOB NOT NULL,
    PRIMARY KEY (creator, external)
);
CREATE TABLE callers (token_hash BLOB PRIMARY KEY, block BLOB NOT NULL, record TEXT NOT NULL, sum BLOB NOT NULL);
CREATE TABLE creators (
    name TEXT PRIMARY KEY,
    generation INTEGER NOT NULL,
    seen_at INTEGER NOT NULL,
    declaration TEXT,
    sum BLOB NOT NULL
);
CREATE TABLE registrations (
    creator TEXT NOT NULL,
    generation INTEGER NOT NULL,
    proof_hash BLOB NOT NULL,
    sum BLOB NOT NULL,
    PRIMARY KEY (creator, generation)
);
CREATE TABLE homes (
    block BLOB NOT NULL,
    run INTEGER NOT NULL,
    began BLOB NOT NULL,
    last BLOB NOT NULL,
    sum BLOB NOT NULL,
    PRIMARY KEY (block, run)
);
CREATE TABLE receipts (
    operation BLOB PRIMARY KEY,
    at INTEGER NOT NULL,
    receipt TEXT NOT NULL,
    sum BLOB NOT NULL
);
CREATE INDEX receipts_at ON receipts(at);
CREATE TABLE tombstones (key BLOB PRIMARY KEY, removed_at INTEGER NOT NULL, sum BLOB NOT NULL);
CREATE INDEX tombstones_removed_at ON tombstones(removed_at);
CREATE TABLE quarantine (
    id INTEGER PRIMARY KEY,
    source TEXT NOT NULL,
    at INTEGER NOT NULL,
    reason TEXT NOT NULL,
    record NOT NULL,
    columns TEXT NOT NULL,
    seen INTEGER,
    sum BLOB NOT NULL
);
";

/// The plugin-data table, added after the first 2.0 stores. An older file
/// still opens: this is created if it is missing, and an older build that
/// does not know the table leaves it alone.
pub(super) const DATA_TABLE: &str = "
CREATE TABLE IF NOT EXISTS data (
    at_kind TEXT NOT NULL,
    at_key BLOB NOT NULL,
    key TEXT NOT NULL,
    value BLOB NOT NULL,
    revision INTEGER NOT NULL,
    sum BLOB NOT NULL,
    PRIMARY KEY (at_kind, at_key, key)
);
";

/// Make the data table if this file was written before it existed.
pub(super) fn ensure_data(conn: &Connection) -> Result<(), Error> {
    conn.execute_batch(DATA_TABLE)?;
    Ok(())
}

/// How long a write waits for a reader from outside.
pub(super) const BUSY: std::time::Duration = std::time::Duration::from_secs(5);

/// What is at a path, told from its first bytes. SQLite never opens a file
/// that is not ours: that alone can change one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Found {
    Nothing,
    Ours,
    Other,
}

pub(super) fn find(path: &Path) -> Result<Found, Error> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Found::Nothing),
        Err(error) => return Err(error.into()),
    };
    let mut header = Vec::with_capacity(100);
    file.by_ref().take(100).read_to_end(&mut header)?;
    if header.is_empty() {
        return Ok(Found::Nothing);
    }
    // https://www.sqlite.org/fileformat2.html#database_header
    let ours = header.starts_with(b"SQLite format 3\0")
        && header.get(68..72) == Some(&APPLICATION.to_be_bytes()[..]);
    Ok(if ours { Found::Ours } else { Found::Other })
}

/// The 1.x store this one would stand beside. One that can't be looked at
/// is there.
pub(super) fn old_store_beside(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    let old = path.with_file_name(name.strip_suffix("v2.sqlite3")?.to_owned() + "v1.sqlite3");
    let looked = old.symlink_metadata();
    let gone = looked.is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound);
    (!gone).then_some(old)
}

/// Refuse where this store may never be, before anything is written there.
pub(super) fn check_place(path: &Path) -> Result<(), Error> {
    phux_config::production::refuse_line_two(path).map_err(Error::Refused)?;
    let old = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with("v1.sqlite3"));
    if old {
        return Err(Error::NotOurs(path.to_path_buf()));
    }
    // A link can lead anywhere, also to a file that is yet to be made, and
    // gives one store two locks.
    for end in ["", "-wal", "-shm", "-journal", ".lock"] {
        let file = beside(path, end);
        if file.is_symlink() {
            return Err(Error::Link(file));
        }
    }
    Ok(())
}

/// One server per store. Released when this drops, or with the process.
#[derive(Debug)]
pub(super) struct Lock {
    file: File,
}

impl Drop for Lock {
    /// Closing the file is not enough. A child this process is just starting
    /// has a copy of it until it runs its own program, and the lock lasts as
    /// long as any copy. Unlocking ends it for all of them.
    fn drop(&mut self) {
        // Closing it is what is left, and that follows.
        let _ = rustix::fs::flock(&self.file, rustix::fs::FlockOperation::Unlock);
    }
}

impl AsRawFd for Lock {
    fn as_raw_fd(&self) -> RawFd {
        self.file.as_raw_fd()
    }
}

impl Lock {
    pub(super) fn take(path: &Path) -> Result<Self, Error> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(beside(path, ".lock"))?;
        Self::hold(file, path)
    }

    /// The lock of the server that this process was until now, which left it
    /// open. It was never free, so whatever else has a copy is in nobody's way.
    pub(super) fn go_on(path: &Path, held: OwnedFd) -> Result<Self, Error> {
        let held = File::from(held);
        let (own, there) = (held.metadata()?, beside(path, ".lock").symlink_metadata());
        if !there.is_ok_and(|there| (there.dev(), there.ino()) == (own.dev(), own.ino())) {
            // Whoever comes next would lock the one that is there now.
            return Self::take(path);
        }
        Self::hold(held, path)
    }

    /// Nothing changes for a file that has the lock already.
    fn hold(file: File, path: &Path) -> Result<Self, Error> {
        use rustix::fs::{FlockOperation, flock};
        match flock(&file, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => Ok(Self { file }),
            Err(rustix::io::Errno::WOULDBLOCK) => Err(Error::InUse(path.to_path_buf())),
            Err(errno) => Err(Error::Io(errno.into())),
        }
    }
}

/// Make the file ours. The identity goes in before anything else and past the
/// write-ahead file, so a crash leaves either nothing or a file [`find`]
/// knows.
pub(super) fn make(path: &Path) -> Result<Connection, Error> {
    // Private from its first byte: it will hold launch environments.
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)?;
    let conn = Connection::open_with_flags(path, flags())?;
    conn.pragma_update(None, "synchronous", "FULL")?;
    conn.pragma_update(None, "application_id", APPLICATION)?;
    conn.pragma_update(None, "user_version", USER_VERSION)?;
    // The file remembers this one.
    conn.pragma_update(None, "journal_mode", "WAL")?;
    configure(&conn)?;
    Ok(conn)
}

/// Open a file that is ours, still changing nothing in it. SQLite may empty
/// one whose making was cut short, and nothing here may write to that: it
/// would no longer say that it is ours.
pub(super) fn connect(path: &Path) -> Result<Connection, Error> {
    let conn = Connection::open_with_flags(path, flags())?;
    keep_as_it_is(&conn, true)?;
    configure(&conn)?;
    Ok(conn)
}

/// Write ahead from now on. A backup is one plain file, so a restored store
/// starts without: there, one reader from outside stops every commit. A
/// reader that is there already puts this off until the next start. Whether
/// this turned it on.
pub(super) fn write_ahead(conn: &Connection) -> Result<bool, Error> {
    if is_write_ahead(conn)? {
        return Ok(false);
    }
    match journal_mode(conn, "PRAGMA journal_mode = WAL") {
        Err(error) if error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy) => Ok(false),
        turned => Ok(turned? == "wal"),
    }
}

pub(super) fn is_write_ahead(conn: &Connection) -> Result<bool, Error> {
    Ok(journal_mode(conn, "PRAGMA journal_mode")? == "wal")
}

fn journal_mode(conn: &Connection, sql: &str) -> rusqlite::Result<String> {
    conn.query_row(sql, [], |row| row.get(0))
}

/// Whether closing leaves the write-ahead file alone, as a refusal must.
pub(super) fn keep_as_it_is(conn: &Connection, keep: bool) -> Result<(), Error> {
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, keep)?;
    Ok(())
}

/// No `CREATE`: the callers know the file is there, and that it is ours.
fn flags() -> OpenFlags {
    OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX
}

fn configure(conn: &Connection) -> Result<(), Error> {
    conn.pragma_update(None, "synchronous", "FULL")?;
    // When the write-ahead file is folded in, the store waits for the drive
    // itself: what is folded in is written nowhere else.
    conn.pragma_update(None, "checkpoint_fullfsync", true)?;
    // What is deleted is gone from the file too: it may have been private.
    conn.pragma_update(None, "secure_delete", true)?;
    // The store does that itself (`Store::fold`).
    conn.pragma_update(None, "wal_autocheckpoint", 0)?;
    conn.busy_timeout(BUSY)?;
    Ok(())
}
