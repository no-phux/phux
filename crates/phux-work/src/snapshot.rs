//! Verified copies of a SQLite store, taken before a schema migration.
//!
//! [`snapshot`] reads through a connection of its own and never writes to or
//! checkpoints the source, so it is safe while another connection owns the
//! store. Copying the file is not: recent commits can live only in the
//! write-ahead file, and a foreign checkpoint reads as a foreign write to an
//! owner that watches `data_version`.
//!
//! Snapshots hold whatever the store holds, secrets included. They are mode
//! `0600`, and nothing here ever overwrites or deletes a finished one.

use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::types::{ToSqlOutput, ValueRef};
use rusqlite::{Connection, OpenFlags};

use crate::id::OpaqueId;

/// Copies tried before a store that keeps changing is refused.
const ATTEMPTS: usize = 5;

/// Free space asked for beyond the source's own size.
const HEADROOM: u64 = 1024 * 1024;

/// Extension of an unpublished copy.
const PARTIAL: &str = "partial";

/// Extension of the journal SQLite can keep beside one.
const PARTIAL_JOURNAL: &str = "partial-journal";

/// Why no snapshot was published. The source is unchanged.
#[derive(Debug, thiserror::Error)]
pub enum SnapshotError {
    /// The filesystem refused a create, sync, or rename.
    #[error("snapshot in {}: {source}", .dir.display())]
    Io {
        /// Where the snapshot was going.
        dir: PathBuf,
        /// What the filesystem said.
        source: io::Error,
    },
    /// SQLite could not read the source or write the copy.
    #[error("snapshot: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// The filesystem holding the snapshots is too full.
    #[error("snapshot needs {needed} bytes free in {}, {available} available", .dir.display())]
    NoSpace {
        /// Where the snapshot was going.
        dir: PathBuf,
        /// Bytes the copy may take.
        needed: u64,
        /// Bytes free now.
        available: u64,
    },
    /// The copy does not hold what the source holds.
    #[error("snapshot failed its check: {0}")]
    Damaged(String),
    /// Other connections committed during every attempt.
    #[error("the store kept changing while it was copied")]
    Changing,
}

/// Where the snapshots of the store at `source` go: `backups/<file name>/`
/// beside it.
#[must_use]
pub fn snapshot_dir(source: &Path) -> PathBuf {
    let mut dir = source.with_file_name("backups");
    dir.extend(source.file_name());
    dir
}

/// Copy the store at `source` into `dir` as a new, checked, owner-only file
/// and return its path. `label` starts the file name: letters, digits, `-`
/// and `_`.
///
/// The copy is one standalone file holding every commit made before the call.
///
/// # Errors
///
/// [`SnapshotError`]; no snapshot was published, unless syncing `dir` after
/// the final rename is what failed.
pub fn snapshot(source: &Path, dir: &Path, label: &str) -> Result<PathBuf, SnapshotError> {
    let conn = || open_read_only(source);
    snapshot_with(&conn, dir, label, &mut || Ok(()))
}

/// [`snapshot`] of a store another process has open now, without so much as
/// touching the files SQLite keeps beside it. [`snapshot`] would make them
/// when they are missing.
///
/// # Errors
///
/// As [`snapshot`], and [`SnapshotError::Sqlite`] when nobody has the store
/// open.
pub fn snapshot_in_use(source: &Path, dir: &Path, label: &str) -> Result<PathBuf, SnapshotError> {
    let conn = || open_untouched(source);
    snapshot_with(&conn, dir, label, &mut || Ok(()))
}

/// Copy what `open` gives, calling `copied` after each copy and before its
/// check.
fn snapshot_with(
    open: &dyn Fn() -> rusqlite::Result<Connection>,
    dir: &Path,
    label: &str,
    copied: &mut dyn FnMut() -> rusqlite::Result<()>,
) -> Result<PathBuf, SnapshotError> {
    let in_dir = |source| SnapshotError::Io {
        dir: dir.to_owned(),
        source,
    };
    check_label(label).map_err(in_dir)?;
    let conn = open()?;
    create_private_dir(dir).map_err(in_dir)?;
    for _ in 0..ATTEMPTS {
        let version = data_version(&conn)?;
        let expected = Contents::read(&conn)?;
        let available = space_available(dir).map_err(in_dir)?;
        check_space(dir, space_needed(&conn)?, available)?;
        let partial = Partial::create(dir).map_err(in_dir)?;
        vacuum_into(&conn, &partial.path)?;
        copied()?;
        // Unchanged means nothing committed since before the count, so the
        // copy must match it exactly.
        if data_version(&conn)? == version {
            sync(&partial.path).map_err(in_dir)?;
            expected.check(&partial.path)?;
            return partial.publish(dir, label).map_err(in_dir);
        }
    }
    Err(SnapshotError::Changing)
}

fn check_label(label: &str) -> io::Result<()> {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_';
    if !label.is_empty() && label.bytes().all(plain) {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("snapshot label {label:?}"),
    ))
}

/// Read-only also keeps SQLite from checkpointing a WAL store when this is
/// the last connection to close.
pub(crate) fn open_read_only(path: &Path) -> rusqlite::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    Ok(conn)
}

/// Read-only, down to the memory SQLite shares between processes.
/// <https://www.sqlite.org/uri.html#urireadonlyshm>
fn open_untouched(path: &Path) -> rusqlite::Result<Connection> {
    use std::fmt::Write as _;

    let mut uri = String::from("file:");
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri.push_str("?mode=ro&readonly_shm=1");
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_URI;
    let conn = Connection::open_with_flags(uri, flags)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    Ok(conn)
}

/// Changes when any other connection commits to, or resets the write-ahead
/// file of, the store `conn` reads.
pub(crate) fn data_version(conn: &Connection) -> rusqlite::Result<i64> {
    conn.pragma_query_value(None, "data_version", |row| row.get(0))
}

fn vacuum_into(conn: &Connection, path: &Path) -> rusqlite::Result<usize> {
    // Bound as bytes, so a path that is not UTF-8 still works.
    let path = ToSqlOutput::Borrowed(ValueRef::Text(path.as_os_str().as_bytes()));
    conn.execute("VACUUM INTO ?1", [path])
}

fn space_needed(conn: &Connection) -> rusqlite::Result<u64> {
    let pages: u32 = conn.pragma_query_value(None, "page_count", |row| row.get(0))?;
    let size: u32 = conn.pragma_query_value(None, "page_size", |row| row.get(0))?;
    Ok(u64::from(pages) * u64::from(size) + HEADROOM)
}

/// Free bytes for this user, or `None` on a filesystem that reports no size.
fn space_available(dir: &Path) -> io::Result<Option<u64>> {
    let stat = rustix::fs::statvfs(dir)?;
    Ok((stat.f_blocks > 0).then(|| stat.f_bavail.saturating_mul(stat.f_frsize)))
}

fn check_space(dir: &Path, needed: u64, available: Option<u64>) -> Result<(), SnapshotError> {
    match available {
        Some(available) if available < needed => Err(SnapshotError::NoSpace {
            dir: dir.to_owned(),
            needed,
            available,
        }),
        _ => Ok(()),
    }
}

/// What a copy must share with its source.
#[derive(Debug, PartialEq, Eq)]
struct Contents {
    user_version: i64,
    /// Rows per table.
    rows: BTreeMap<String, i64>,
}

impl Contents {
    /// Read everything inside one transaction.
    fn read(conn: &Connection) -> rusqlite::Result<Self> {
        let tx = conn.unchecked_transaction()?;
        let user_version = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let tables = tx
            .prepare("SELECT name FROM sqlite_schema WHERE type = 'table'")?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        let mut rows = BTreeMap::new();
        for table in tables {
            let sql = format!("SELECT COUNT(*) FROM \"{}\"", table.replace('"', "\"\""));
            let count = tx.query_row(&sql, [], |row| row.get(0))?;
            rows.insert(table, count);
        }
        Ok(Self { user_version, rows })
    }

    /// Reopen the copy at `path` and compare it with these contents.
    fn check(&self, path: &Path) -> Result<(), SnapshotError> {
        let conn = open_read_only(path)?;
        let verdict: String = conn.pragma_query_value(None, "integrity_check", |row| row.get(0))?;
        if verdict != "ok" {
            return Err(SnapshotError::Damaged(verdict));
        }
        let found = Self::read(&conn)?;
        if found != *self {
            return Err(SnapshotError::Damaged(format!(
                "expected {self:?}, found {found:?}"
            )));
        }
        Ok(())
    }
}

/// An unpublished copy, removed on drop.
struct Partial {
    path: PathBuf,
}

impl Partial {
    /// Create it empty and owner-only; SQLite fills an empty file in place.
    fn create(dir: &Path) -> io::Result<Self> {
        let path = dir.join(format!(".{}.{PARTIAL}", unique()?));
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        Ok(Self { path })
    }

    fn publish(self, dir: &Path, label: &str) -> io::Result<PathBuf> {
        let time = jiff::Timestamp::now().strftime("%Y%m%dT%H%M%SZ");
        // The random part keeps the rename from landing on an older snapshot.
        let path = dir.join(format!("{label}-{time}-{}.sqlite3", unique()?));
        fs::rename(&self.path, &path)?;
        sync_dir(dir)?;
        Ok(path)
    }
}

impl Drop for Partial {
    fn drop(&mut self) {
        // After a publish the name is already gone.
        let _ = fs::remove_file(&self.path);
        let _ = fs::remove_file(self.path.with_extension(PARTIAL_JOURNAL));
    }
}

/// Remove unpublished copies a crash left in `dir`. Published snapshots stay.
///
/// Only for a caller that holds the store's lock: without it, another process
/// may still be writing one of these.
pub fn clear_stale_partials(dir: &Path) {
    // Best effort: a leftover costs space, never correctness.
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_name().to_str().is_some_and(is_partial) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Whether `name` is one [`Partial::create`] or its SQLite journal takes.
fn is_partial(name: &str) -> bool {
    name.strip_prefix('.')
        .and_then(|name| name.split_once('.'))
        .is_some_and(|(id, extension)| {
            id.len() == 32
                && id.bytes().all(|byte| byte.is_ascii_hexdigit())
                && [PARTIAL, PARTIAL_JOURNAL].contains(&extension)
        })
}

fn unique() -> io::Result<String> {
    OpaqueId::generate()
        .map(OpaqueId::to_hex)
        .map_err(io::Error::other)
}

/// Create `dir` and any missing parents mode `0700`, each synced into its
/// parent. A directory that exists keeps its mode.
fn create_private_dir(dir: &Path) -> io::Result<()> {
    if dir.as_os_str().is_empty() || dir.is_dir() {
        return Ok(());
    }
    let parent = dir.parent().unwrap_or_else(|| Path::new(""));
    create_private_dir(parent)?;
    match DirBuilder::new().mode(0o700).create(dir) {
        Err(err) if err.kind() != io::ErrorKind::AlreadyExists || !dir.is_dir() => Err(err),
        _ => sync_dir(parent),
    }
}

fn sync_dir(dir: &Path) -> io::Result<()> {
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    sync(dir)
}

fn sync(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
}

#[cfg(test)]
mod tests;
