//! Why the 2.0 store refused.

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

    /// SQLite's word for a damaged file is ours too, and either way the
    /// backups of the store at `path` are offered.
    pub(super) fn at(self, path: &Path) -> Self {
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
        |newest| format!("; the newest backup is {}", newest.display()),
    )
}
