//! The organization store (ADR-0162): where committed sessions, resources,
//! arrangements, and receipts live.
//!
//! [`OrgStore`] is the seam [`crate::ServerState::commit`] writes through:
//! every transition commits here, in one transaction with its receipt and
//! the journal position, before memory changes. [`SqliteOrgStore`] is the
//! durable store; `MemOrgStore` keeps nothing and serves in-process
//! servers and tests.
//!
//! Writes are incremental: each [`phux_core::Delta`] upserts or deletes one row, so a
//! membership move touches a few rows however many records exist. Records
//! are stored as JSON beside the indexed columns queries need (session
//! membership, execution state, intake), in the format's own types (`v1`):
//! a change to `phux-core` never changes a stored byte.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use phux_config::socket::LINE_ONE_SOCKET;
use phux_core::{
    Arrangement, Authority, InstanceId, InvariantViolation, OperationId, Org, Receipt, Resource,
    Session, Stamp, Transition,
};

mod sqlite;
pub(crate) mod v1;
#[cfg(feature = "line2")]
pub mod v2;
#[cfg(feature = "line2")]
pub(crate) use sqlite::decode_row;
pub use sqlite::{SCHEMA_VERSION, SqliteOrgStore};

/// Receipts older than this are pruned.
pub(crate) const RECEIPT_HORIZON_MS: u64 = 24 * 60 * 60 * 1000;

/// At most this many receipts are kept; the oldest go first.
pub(crate) const RECEIPT_CAP: usize = 10_000;

/// Tombstones of removed resources are kept this long.
pub(crate) const TOMBSTONE_HORIZON_MS: u64 = 30 * 24 * 60 * 60 * 1000;

/// Where a server keeps its organization store.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum OrgStoreLocation {
    /// A SQLite file at this path.
    Path(PathBuf),
    /// Process memory only: records die with the server. In-process tests
    /// and embedders that persist nothing use it.
    #[default]
    Memory,
}

impl OrgStoreLocation {
    /// The production location for the server listening on `socket`.
    ///
    /// The profile's own socket (`<runtime_dir>/phux.sock`) keeps
    /// `<state_dir>/org/v1.sqlite3`. Any other socket gets a store of its
    /// own under `<state_dir>/org/sockets/`, named by the escaped socket
    /// path, so two servers of one profile never share records: each would
    /// otherwise write its own sessions into the other's store, and a
    /// session name both used would make the next start refuse the store.
    #[must_use]
    pub fn for_socket(socket: &Path) -> Self {
        Self::Path(store_in(&phux_config::instance::state_dir(), socket))
    }

    /// Open the store this location names.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the file cannot be opened, migrated, or is a
    /// newer schema than this binary reads.
    pub fn open(&self) -> Result<Box<dyn OrgStore>, StoreError> {
        Ok(match self {
            Self::Path(path) => Box::new(SqliteOrgStore::open(path)?),
            Self::Memory => Box::new(MemOrgStore::default()),
        })
    }
}

/// Where in the state directory `state` the server on `socket` keeps its store.
pub(crate) fn store_in(state: &Path, socket: &Path) -> PathBuf {
    let org = state.join("org");
    if socket == phux_config::instance::runtime_dir().join(LINE_ONE_SOCKET) {
        return org.join("v1.sqlite3");
    }
    org.join("sockets")
        .join(format!("{}.v1.sqlite3", escape_socket(socket)))
}

/// A socket path as one file name: ASCII letters, digits, `-`, and `_`
/// stand for themselves; every other byte is `%XX`, so distinct paths
/// never share a name.
pub(crate) fn escape_socket(socket: &Path) -> String {
    use std::fmt::Write as _;
    use std::os::unix::ffi::OsStrExt as _;
    let mut name = String::new();
    for &byte in socket.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' {
            name.push(char::from(byte));
        } else {
            let _ = write!(name, "%{byte:02X}");
        }
    }
    name
}

/// Why a store operation failed. A failed commit leaves the store as it
/// was.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// SQLite reported an error.
    #[error("org store: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// A record did not encode or decode.
    #[error("org store record codec: {0}")]
    Codec(#[from] serde_json::Error),
    /// Creating the store directory failed.
    #[error("org store io: {0}")]
    Io(#[from] std::io::Error),
    /// The copy a migration needs first failed, so nothing was migrated.
    #[error("org store {} not migrated: {source}", .path.display())]
    Snapshot {
        /// The store that was left as it was.
        path: PathBuf,
        /// Why it could not be copied.
        source: phux_work::snapshot::SnapshotError,
    },
    /// The file's schema is newer than this binary reads.
    #[error("org store schema version {found} is newer than this binary reads ({supported})")]
    UnsupportedVersion {
        /// The file's version.
        found: i64,
        /// The newest version this binary reads.
        supported: i64,
    },
    /// Stored data is inconsistent.
    #[error("org store corrupt: {0}")]
    Corrupt(String),
    /// Another connection committed after this owner's snapshot was opened.
    #[error(
        "org store {} changed through another connection; refusing stale writes; \
         keep one server for this store and reopen it before continuing",
        .0.display()
    )]
    StaleWriter(PathBuf),
    /// Another server holds the store, most likely on another machine
    /// sharing this home with the same identity.
    #[error(
        "org store {} is held by another phux server; it may run on another \
         machine sharing this home; refusing to share the store",
        .0.display()
    )]
    InUse(PathBuf),
    /// A test asked the store to fail.
    #[error("org store write failed (injected)")]
    Injected,
}

/// Everything a store holds, as loaded at startup.
#[derive(Debug, Clone)]
pub struct StoredOrg {
    /// The authority record and its designated Intake.
    pub authority: Authority,
    /// Every session record.
    pub sessions: Vec<Session>,
    /// Every resource record.
    pub resources: Vec<Resource>,
    /// Every arrangement record.
    pub arrangements: Vec<Arrangement>,
    /// Every stored receipt this binary can decode. Expired ones stay until
    /// the next commit prunes them.
    pub receipts: Vec<Receipt>,
    /// Stored receipts this binary cannot decode.
    pub unreadable_receipts: Vec<UnreadableReceipt>,
    /// The journal position of the last commit.
    pub journal_seq: u64,
    /// The first numbers no earlier run can have given out. `None` from a
    /// store that a phux without this record wrote.
    pub first_free: Option<FirstFree>,
}

/// The first pane and session wire ids that were never given out, so that no
/// later pane answers to the `@N` of one that is gone.
///
/// A phux without this record does not move it. Panes that such a phux made
/// still move the start past themselves; the numbers of those it also closed
/// are not known here, and may be given again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirstFree {
    /// The next pane's `@N`.
    pub pane: u32,
    /// The next session's wire id.
    pub session: u32,
}

impl StoredOrg {
    /// Rebuild the organization these records describe for `instance`.
    ///
    /// # Errors
    ///
    /// [`InvariantViolation`] when the records do not form a valid org.
    pub fn restore(self, instance: InstanceId) -> Result<Org, InvariantViolation> {
        Org::restore(
            self.authority,
            instance,
            self.sessions,
            self.resources,
            self.arrangements,
            self.receipts,
        )
    }
}

/// A stored receipt whose row this binary cannot decode, typically one a newer
/// binary wrote for an [`phux_core::Op`] variant this one lacks.
///
/// The row stays in the store, so the binary that wrote it can still read it
/// after a roll forward. Its id stays claimed: treating the receipt as absent
/// would let a retry of that operation run a second time, so the server
/// refuses the id until the row would have expired anyway.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnreadableReceipt {
    /// The operation the row answers for, from its indexed column.
    pub operation: OperationId,
    /// When the operation committed, from its indexed column.
    pub at: Stamp,
}

/// The durable side of [`crate::ServerState::commit`].
pub trait OrgStore: Send + fmt::Debug {
    /// The stored organization, or `None` when the store has never been
    /// written.
    ///
    /// # Errors
    ///
    /// [`StoreError`] on a read or decode failure.
    fn load(&mut self) -> Result<Option<StoredOrg>, StoreError>;

    /// Commit one transition, its receipt, and the journal position in one
    /// transaction, then prune expired receipts and tombstones.
    ///
    /// # Errors
    ///
    /// [`StoreError`]; nothing was written.
    fn commit(
        &mut self,
        transition: &Transition,
        journal_seq: u64,
        now: Stamp,
    ) -> Result<(), StoreError>;

    /// Store `first` with the next [`Self::commit`], in its transaction.
    fn set_first_free(&mut self, first: FirstFree);

    /// Write a whole organization in one transaction: the authority and every
    /// record. Records already stored under the same keys are replaced.
    ///
    /// # Errors
    ///
    /// [`StoreError`]; nothing was written.
    fn import(&mut self, org: &Org) -> Result<(), StoreError>;

    /// Where the store lives, for logs; `None` in memory.
    fn path(&self) -> Option<&Path>;
}

/// A store that keeps nothing. Commits succeed unless a test armed
/// [`MemOrgStore::fail_commits`].
#[derive(Debug, Clone, Default)]
pub(crate) struct MemOrgStore {
    fail: Arc<AtomicBool>,
}

impl MemOrgStore {
    /// A handle that makes every later commit and import fail while set.
    #[must_use]
    #[cfg(test)]
    pub(crate) fn fail_commits(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.fail)
    }

    fn check(&self) -> Result<(), StoreError> {
        if self.fail.load(Ordering::Relaxed) {
            Err(StoreError::Injected)
        } else {
            Ok(())
        }
    }
}

impl OrgStore for MemOrgStore {
    fn load(&mut self) -> Result<Option<StoredOrg>, StoreError> {
        Ok(None)
    }

    fn commit(&mut self, _: &Transition, _: u64, _: Stamp) -> Result<(), StoreError> {
        self.check()
    }

    fn set_first_free(&mut self, _: FirstFree) {}

    fn import(&mut self, _: &Org) -> Result<(), StoreError> {
        self.check()
    }

    fn path(&self) -> Option<&Path> {
        None
    }
}

#[cfg(test)]
pub(crate) mod tests;
