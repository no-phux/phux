//! Why the 2.0 store refused.

use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use phux_core::block::BlockKey;

/// Why a store operation failed. A failed one wrote nothing.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// SQLite reported an error.
    #[error("2.0 store: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// A row could not be written so that it reads back.
    #[error("2.0 store row: {0}")]
    Row(#[from] serde_json::Error),
    /// The filesystem refused.
    #[error("2.0 store: {0}")]
    Io(#[from] std::io::Error),
    /// A 1.x phux keeps its state there.
    #[error("{0}")]
    Refused(String),
    /// There is no store here.
    #[error("no 2.0 store at {}", .0.display())]
    Missing(PathBuf),
    /// Only a 1.x store is here, or one beside a 2.0 store that was never
    /// finished. Neither opening nor making a store converts one.
    #[error("{} is a 1.x store and there is no 2.0 store beside it; convert it first", .0.display())]
    OnlyOld(PathBuf),
    /// The file is something else, such as a 1.x store.
    #[error("{} is not a 2.0 store", .0.display())]
    NotOurs(PathBuf),
    /// Making the store never finished: nothing in it or beside it holds a
    /// record. It may be made again.
    #[error("the 2.0 store at {} was never finished", .0.display())]
    Unfinished(PathBuf),
    /// There is a store here already.
    #[error("there is already a 2.0 store at {}", .0.display())]
    Exists(PathBuf),
    /// Another server holds the store.
    #[error("the 2.0 store at {} is held by another phux server", .0.display())]
    InUse(PathBuf),
    /// The server is at its end, and the store may be another's by now.
    #[error("the server has ended and stores nothing any more")]
    LetGo,
    /// Another connection wrote to it, so what this server knows is old.
    #[error(
        "the 2.0 store at {} changed through another connection; refusing stale writes",
        .0.display()
    )]
    StaleWriter(PathBuf),
    /// A newer build wrote something this one would misread.
    #[error("the 2.0 store needs a build that reads format {needs}; this one reads {reads}")]
    TooNew {
        /// The oldest reader the file allows.
        needs: u32,
        /// What this build reads.
        reads: u32,
    },
    /// The file is damaged beyond what can be put right for certain. It was
    /// not changed.
    #[error("the 2.0 store is damaged: {why}{}", offer(.backups))]
    Damaged {
        /// What is wrong.
        why: String,
        /// Copies of it from before, the newest first.
        backups: Vec<PathBuf>,
    },
    /// The backup can't take the store's place. Nothing was changed.
    #[error("{} can't be restored: {why}", .backup.display())]
    BadBackup {
        /// The backup.
        backup: PathBuf,
        /// What is wrong with it.
        why: String,
    },
    /// The backup is of another host's store. Nothing was changed.
    #[error("{} is a store of another host; its blocks and keys are not this one's", .0.display())]
    OtherHost(PathBuf),
    /// The disk is full. The store is as it was.
    #[error("the disk that holds the 2.0 store at {} is full; free some space and try again", .0.display())]
    Full(PathBuf),
    /// The records to start with break a rule.
    #[error("the records for a new 2.0 store are not valid: {0}")]
    Seed(String),
    /// A link where the store or one of its files should be.
    #[error("{} is a link; a 2.0 store must be a plain file", .0.display())]
    Link(PathBuf),
    /// A commit before this one never arrived, or this one is old.
    #[error("commit {given} was given to the 2.0 store, which needs {needs} next")]
    OutOfOrder {
        /// The one it needs.
        needs: u64,
        /// The one it was given.
        given: u64,
    },
    /// The bytes that belong to a block's options or saved state did not come
    /// with the request, or are not the ones it named.
    #[error("the {what} of block {block} {why}")]
    Beside {
        /// The block.
        block: BlockKey,
        /// Options or saved state.
        what: &'static str,
        /// What is wrong with them.
        why: &'static str,
    },
}

impl Error {
    pub(super) const fn damaged(why: String) -> Self {
        let backups = Vec::new();
        Self::Damaged { why, backups }
    }

    fn is_full(&self, left: impl FnOnce() -> Option<u64>) -> bool {
        use rusqlite::ErrorCode::{CannotOpen, DiskFull, SystemIoFailure};
        use std::io::ErrorKind::{QuotaExceeded, StorageFull};
        match self {
            // It could not make its shared-memory file as large as it must
            // be, or not even begin it. One it may not open has another code.
            Self::Sqlite(rusqlite::Error::SqliteFailure(error, _))
                if matches!(
                    error.extended_code,
                    rusqlite::ffi::SQLITE_IOERR_SHMSIZE | rusqlite::ffi::SQLITE_IOERR_SHMOPEN
                ) =>
            {
                true
            }
            Self::Sqlite(error) => match error.sqlite_error_code() {
                Some(DiskFull) => true,
                Some(SystemIoFailure | CannotOpen) => left().is_some_and(|left| left < NEEDS),
                _ => false,
            },
            Self::Io(error) => matches!(error.kind(), StorageFull | QuotaExceeded),
            _ => false,
        }
    }

    /// SQLite's word for a damaged file is ours too, and either way the
    /// backups of the store at `path` are offered.
    ///
    /// On a full disk SQLite may only say "disk I/O error": it can't make a
    /// file it needs before it reads anything.
    pub(super) fn at(self, path: &Path) -> Self {
        if self.is_full(|| space_left(path)) {
            return Self::Full(path.to_path_buf());
        }
        let why = match self {
            Self::Damaged { why, .. } => why,
            Self::Sqlite(error) if is_damage(&error) => error.to_string(),
            other => return other,
        };
        Self::Damaged {
            why,
            backups: super::backups(path),
        }
    }
}

/// With less than this free, a failure to read or write is put down to that.
/// SQLite needs room for its shared-memory file and for a commit.
pub(super) const NEEDS: u64 = 1024 * 1024;

/// Whether another program could open the store at `path`.
///
/// It can do that only once the server before is gone, and with it every other
/// way. So this writes many times what a start does, beside the store: a quota
/// counts there too. It is enough as long as opening one makes no copy of it.
///
/// # Errors
///
/// [`Error::Full`], or [`Error::Io`] when nothing can be written there any more.
pub fn has_room(path: &Path) -> Result<(), Error> {
    // For tests, which can't fill a disk.
    if cfg!(debug_assertions) && path.with_extension("full").exists() {
        return Err(Error::Full(path.to_path_buf()));
    }
    let writes = |dir| {
        let mut file = tempfile::tempfile_in(dir)?;
        io::copy(&mut io::repeat(0).take(8 * NEEDS), &mut file)
    };
    match path.parent().map(writes) {
        Some(Err(why)) => match Error::Io(why).at(path) {
            Error::Io(why) if why.kind() != io::ErrorKind::ReadOnlyFilesystem => Ok(()),
            no => Err(no),
        },
        _ => Ok(()),
    }
}

/// Free bytes for this user where the store is.
pub(super) fn space_left(path: &Path) -> Option<u64> {
    let disk = rustix::fs::statvfs(path.parent()?).ok()?;
    (disk.f_blocks > 0).then(|| disk.f_bavail.saturating_mul(disk.f_frsize))
}

/// Whether SQLite can't read the file, or it holds a value nobody stored.
fn is_damage(error: &rusqlite::Error) -> bool {
    use rusqlite::Error::{
        FromSqlConversionFailure, IntegralValueOutOfRange, InvalidColumnType, Utf8Error,
    };
    use rusqlite::ErrorCode::{ConstraintViolation, DatabaseCorrupt, NotADatabase};
    let code = error.sqlite_error_code();
    matches!(
        code,
        Some(DatabaseCorrupt | NotADatabase | ConstraintViolation)
    ) || matches!(
        error,
        FromSqlConversionFailure(..)
            | IntegralValueOutOfRange(..)
            | InvalidColumnType(..)
            | Utf8Error(..)
    )
}

fn offer(backups: &[PathBuf]) -> String {
    backups.first().map_or_else(
        || "; there is no backup of it".to_owned(),
        |newest| {
            format!(
                "; its newest backup is {}, which must not be copied over it by hand",
                newest.display()
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::Error;

    fn sqlite(code: i32) -> Error {
        rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None).into()
    }

    #[test]
    fn who_looks_for_room_leaves_nothing() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let store = dir.path().join("v2.sqlite3");
        assert!(super::has_room(&store).is_ok());
        assert_eq!(std::fs::read_dir(&dir)?.count(), 0);
        std::fs::write(dir.path().join("v2.full"), "")?;
        assert!(matches!(super::has_room(&store), Err(Error::Full(_))));
        Ok(())
    }

    #[test]
    fn a_full_disk_is_called_one_whatever_sqlite_calls_it() {
        use rusqlite::ffi::{
            SQLITE_BUSY, SQLITE_FULL, SQLITE_IOERR_READ, SQLITE_IOERR_SHMOPEN, SQLITE_IOERR_SHMSIZE,
        };
        let full = |error: &Error, left| error.is_full(|| left);
        assert!(full(&sqlite(SQLITE_FULL), Some(1 << 30)));
        // Only a full disk stops it from making that file larger.
        assert!(full(&sqlite(SQLITE_IOERR_SHMSIZE), Some(1 << 30)));
        assert!(full(&sqlite(SQLITE_IOERR_SHMOPEN), Some(1 << 30)));
        assert!(full(&sqlite(SQLITE_IOERR_READ), Some(600 * 1024)));
        assert!(!full(&sqlite(SQLITE_IOERR_READ), Some(1 << 30)));
        assert!(!full(&sqlite(SQLITE_IOERR_READ), None));
        assert!(!full(&sqlite(SQLITE_BUSY), Some(0)));
        let io = |kind: std::io::ErrorKind| Error::Io(kind.into());
        assert!(full(&io(std::io::ErrorKind::StorageFull), None));
        assert!(!full(&io(std::io::ErrorKind::NotFound), Some(0)));
    }
}
