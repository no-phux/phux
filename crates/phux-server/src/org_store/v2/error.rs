//! Why the 2.0 store refused.

use std::path::PathBuf;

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
    /// Only a 1.x store is here. Opening never converts one.
    #[error("{} is a 1.x store and there is no 2.0 store beside it; convert it first", .0.display())]
    OnlyOld(PathBuf),
    /// The file is something else, such as a 1.x store.
    #[error("{} is not a 2.0 store", .0.display())]
    NotOurs(PathBuf),
    /// Making the store never finished. Nothing was ever kept in it, so it may
    /// be made again.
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
    /// The host's own rows are damaged, and no other row can say what they
    /// held.
    #[error("the 2.0 store is damaged: {0}")]
    Damaged(String),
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
