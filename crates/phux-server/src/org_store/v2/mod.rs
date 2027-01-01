//! The 2.0 store: one host's [`Model`] in one SQLite file, `v2.sqlite3`.
//!
//! Only the server (`server`) uses it. It refuses every place where a 1.x phux keeps its
//! state, and it knows its own files by a mark in their first bytes, so it can
//! never open a 1.x store. Opening never converts one either.
//!
//! # What is written, and when
//!
//! [`Store::commit`] writes one [`Transition`] of [`phux_core::block::apply`]
//! in one transaction: every record, the creators' bytes that came beside the
//! request, the receipt and the journal position. A crash leaves all of it or
//! none. Commit first, then change memory, then run the effects.
//!
//! The cost follows what changed: each delta is one row found by its key.
//!
//! # What survives
//!
//! Rows go through [`phux_core::block::write_row`] and
//! [`phux_core::block::read_row`], which keep every field and choice they do
//! not know. Options and saved state are byte columns nobody here reads.
//! Columns a newer build added keep their values.
//!
//! # Damage
//!
//! Opening checks every page, every row's checksum and the write-ahead file.
//! What the damaged thing was is put right only when that is certain.
//! Otherwise it is set aside as it was ([`SetAside`]), the least that is safe
//! takes its place, and [`Opened::unseen`] says so on every start until the
//! person has seen it. When not even that can be done the file is refused
//! unchanged ([`Error::Damaged`]), and [`Store::restore`] puts a backup in its
//! place. It is never called missing or unfinished while any part of it may
//! hold a record.
//!
//! One loss can't be found: a write-ahead file cut short in the middle looks
//! just as a crash leaves it, so the commits in the part that is gone are
//! missing without a word.

mod absent;
mod copies;
mod creators;
mod data;
mod error;
mod log;
mod mend;
mod open;
mod read;
mod restore;
mod rows;
mod schema;
mod shown;
mod table;
mod write;

use std::collections::BTreeMap;
use std::os::fd::{AsRawFd as _, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use phux_core::Stamp;
use phux_core::block::{BlockKey, Kept, Model, Payload, Rows, Run, Transition, read_row};
use phux_work::snapshot::{SnapshotError, snapshot, snapshot_dir};
use rusqlite::types::Value;
use rusqlite::{Connection, Transaction, TransactionBehavior};

pub use copies::{copy_each_day, is_kept_up, set_aside};
pub use creators::{Creator, IDLE_LINES, LineHashes, Registration};
pub use data::{Kept as DataKept, Refuse as DataRefuse};
pub use error::{Error, has_room};
pub use mend::SetAside;
pub use read::Claimed;
pub use restore::{Restored, Whose};
pub use schema::{FORMAT, MIN_READER, READS};
pub use shown::Place;
pub use write::Beside;

use schema::Lock;
use table::Shape;
use write::Db;

/// How long a receipt is kept. Memory must forget what the store forgets:
/// [`Model::prune_receipts`] with this, [`RECEIPT_CAP`] and
/// [`phux_core::block::YOUNG_MS`].
pub const RECEIPT_HORIZON_MS: u64 = 24 * 60 * 60 * 1000;

/// The most receipts kept, but for those that are young.
pub const RECEIPT_CAP: usize = 10_000;

/// An open 2.0 store. It holds the store's lock until it drops.
#[derive(Debug)]
pub struct Store {
    conn: Connection,
    path: PathBuf,
    lock: Lock,
    /// Rows in `receipts`, so that keeping to the most allowed is not a scan
    /// on every commit.
    receipts: u64,
    shape: Shape,
    /// Size of the write-ahead file at which it is folded into the store.
    fold_at: u64,
    /// SQLite changes this only for commits through another connection. Never
    /// refreshed: such a commit makes this server's memory old.
    data_version: i64,
}

/// A store and everything it holds.
#[derive(Debug)]
pub struct Opened {
    /// The store.
    pub store: Store,
    /// Its records.
    pub model: Model,
    /// Requests whose ids are used and whose answers are lost. The server
    /// refuses them itself: core can't.
    pub claimed: Vec<Claimed>,
    /// Whether this start had to put anything right.
    pub mended: bool,
    /// Everything set aside that nobody has been told of, from this start and
    /// earlier ones. Tell the person, offer [`Self::backups`], and then say
    /// so ([`Store::seen`]).
    pub unseen: Vec<SetAside>,
    /// Copies of the store from before, the newest first.
    pub backups: Vec<PathBuf>,
    /// The journal position of the last commit.
    pub journal_seq: u64,
}

/// What a new store starts with.
#[derive(Debug, Clone)]
pub struct Seed {
    /// Its records: [`Model::new`]'s for a new host, or converted ones.
    pub rows: Rows,
    /// The creators' bytes, by block.
    pub payloads: BTreeMap<BlockKey, Payload>,
    /// Requests carried out before, whose ids must stay used.
    pub claimed: Vec<Claimed>,
    /// The journal position to go on from.
    pub journal_seq: u64,
    /// Where converted records came from, for a person to read. Without it, no
    /// store is made beside a 1.x one: that would hide everything in it.
    pub migrated_from: Option<String>,
}

impl Seed {
    /// `rows` and nothing beside them.
    #[must_use]
    pub const fn new(rows: Rows) -> Self {
        Self {
            rows,
            payloads: BTreeMap::new(),
            claimed: Vec::new(),
            journal_seq: 0,
            migrated_from: None,
        }
    }
}

/// Begin a write. Taking the write lock first keeps every other connection
/// out between the check and the commit.
fn begin<'c>(
    conn: &'c mut Connection,
    expected: i64,
    path: &Path,
) -> Result<Transaction<'c>, Error> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if data_version(&tx)? != expected {
        return Err(Error::StaleWriter(path.to_path_buf()));
    }
    Ok(tx)
}

fn data_version(conn: &Connection) -> Result<i64, Error> {
    Ok(conn.pragma_query_value(None, "data_version", |row| row.get(0))?)
}

/// Copies of the store at `path`, the newest first ([`Store::snapshot`],
/// [`copy_each_day`]). One from a time that is not yet, by more than a day, was
/// made while the clock was wrong, and comes after all others.
#[must_use]
pub fn backups(path: &Path) -> Vec<PathBuf> {
    let latest = SystemTime::now() + Duration::from_hours(24);
    let entries = std::fs::read_dir(snapshot_dir(path)).into_iter().flatten();
    let mut found: Vec<_> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let is_copy = entry.path().extension()? == "sqlite3";
            let made = entry.metadata().ok()?.modified().ok()?;
            is_copy.then_some((made <= latest, made, entry.path()))
        })
        .collect();
    found.sort();
    found.into_iter().rev().map(|(.., path)| path).collect()
}

impl Store {
    /// Make the store at `path` and put everything in `seed` into it, all in
    /// one commit. What it refuses to hold again, it refuses here.
    ///
    /// The directory must exist. A file whose making was cut short is made
    /// again.
    ///
    /// # Errors
    ///
    /// [`Error`]; what was at `path` is still there.
    pub fn create(path: &Path, seed: &Seed, now: Stamp) -> Result<Self, Error> {
        Self::make(path, seed, now).map_err(|error| error.at(path))
    }

    /// Open the store at `path` and read it. Rows that can't be used are set
    /// aside and never stop the rest.
    ///
    /// # Errors
    ///
    /// [`Error`]. [`Error::Missing`] and [`Error::Unfinished`] are the only
    /// ones after which [`Self::create`] is right. Nothing was changed.
    pub fn open(path: &Path, now: Stamp) -> Result<Opened, Error> {
        Self::read(path, now).map_err(|error| error.at(path))
    }

    /// [`Self::open`] in the process that had it open before it became another
    /// program, with the lock from then ([`Self::lock`]).
    ///
    /// # Errors
    ///
    /// As [`Self::open`]. The lock is free then.
    pub fn go_on(path: &Path, held: OwnedFd, now: Stamp) -> Result<Opened, Error> {
        let opened = Lock::go_on(path, held);
        let opened = opened.and_then(|lock| Self::read_as(path, now, None, Some(lock)));
        opened.map_err(|error| error.at(path))
    }

    /// The open file that has the store's lock.
    #[must_use]
    pub fn lock(&self) -> RawFd {
        self.lock.as_raw_fd()
    }

    fn begin(&mut self) -> Result<(&Shape, Transaction<'_>), Error> {
        let tx = begin(&mut self.conn, self.data_version, &self.path)?;
        Ok((&self.shape, tx))
    }

    /// Whether each commit waits for the disk, as it does at first. One that
    /// does waits for all before it too. Without, a machine that fails
    /// forgets the last ones, but never one in the middle: only for what the
    /// next start would do again.
    ///
    /// # Errors
    ///
    /// [`Error`]; it is as it was.
    pub fn wait_for_disk(&self, waits: bool) -> Result<(), Error> {
        // Without the log, a commit that does not wait can spoil the file.
        let waits = waits || !schema::is_write_ahead(&self.conn)?;
        let mode = if waits { "FULL" } else { "NORMAL" };
        Ok(self.conn.pragma_update(None, "synchronous", mode)?)
    }

    /// Write everything one request changed. It is on disk when this returns,
    /// unless [`Self::wait_for_disk`] says otherwise.
    ///
    /// `journal_seq` is this commit's number: one more than the last. A
    /// caller that lost a commit on the way is stopped here, before the store
    /// and its memory part.
    ///
    /// # Errors
    ///
    /// [`Error`]; nothing was written, and memory must not change either.
    pub fn commit(
        &mut self,
        transition: &Transition,
        beside: &Beside,
        journal_seq: u64,
        now: Stamp,
    ) -> Result<(), Error> {
        self.write(transition, beside, journal_seq, now)
            .map_err(|error| error.at(&self.path))
    }

    fn write(
        &mut self,
        transition: &Transition,
        beside: &Beside,
        journal_seq: u64,
        now: Stamp,
    ) -> Result<(), Error> {
        let mut receipts = self.receipts;
        let (shape, tx) = self.begin()?;
        let db = Db {
            tx: &tx,
            shape,
            now,
        };
        let last = shape.number(&tx, "journal_seq")?;
        let last = last.ok_or_else(|| Error::damaged("its journal_seq is missing".to_owned()))?;
        if journal_seq != last + 1 {
            return Err(Error::OutOfOrder {
                needs: last + 1,
                given: journal_seq,
            });
        }
        for delta in &transition.deltas {
            receipts += db.apply(delta, beside)?;
        }
        if let Some(receipt) = &transition.receipt {
            receipts += db.put_receipt(receipt)?;
        }
        db.put_homes(&transition.deltas, beside)?;
        for (block, name) in &beside.forget {
            read::forget(&db, *block, name.as_deref())?;
        }
        db.put_meta("journal_seq", &journal_seq.to_be_bytes())?;
        let receipts = db.prune(receipts)?;
        tx.commit()?;
        self.receipts = receipts;
        if !beside.forget.is_empty() {
            self.fold_soon();
        }
        self.fold_if_large();
        Ok(())
    }

    /// What a block's creator stored for it. Only for that creator.
    ///
    /// # Errors
    ///
    /// [`Error`] when it can't be read, or is not what was stored.
    pub fn payload(&self, block: BlockKey) -> Result<Option<Payload>, Error> {
        write::payload(&self.conn, &self.shape, block)
    }

    /// A block's earlier runs of the last 30 days, first to last. The one it has now is in its
    /// record. A run that can't be read is left out and stays stored.
    ///
    /// # Errors
    ///
    /// [`Error`] when the store can't be read.
    pub fn past_runs(&self, block: BlockKey) -> Result<Vec<Kept<Run>>, Error> {
        let mut statement = self
            .conn
            .prepare_cached("SELECT record FROM runs WHERE block = ?1 ORDER BY run")?;
        let texts = statement.query_map([block.as_bytes().as_slice()], |row| {
            row.get::<_, rusqlite::types::Value>(0)
        })?;
        let mut runs = Vec::new();
        for text in texts {
            if let rusqlite::types::Value::Text(text) = text? {
                runs.extend(read_row::<Kept<Run>>(&text));
            }
        }
        Ok(runs)
    }

    /// Whether a block with this key was here and is gone. Forgotten after 30
    /// days.
    ///
    /// # Errors
    ///
    /// [`Error`] when the store can't be read.
    pub fn is_gone(&self, block: BlockKey) -> Result<bool, Error> {
        let gone = self
            .conn
            .prepare_cached("SELECT EXISTS (SELECT 1 FROM tombstones WHERE key = ?1)")?
            .query_row([block.as_bytes().as_slice()], |row| row.get(0))?;
        Ok(gone)
    }

    /// Everything ever set aside, oldest first. Nothing deletes any of it.
    ///
    /// # Errors
    ///
    /// [`Error`] when the store can't be read.
    pub fn set_aside(&self) -> Result<Vec<SetAside>, Error> {
        read::quarantine(&self.conn, &self.shape, false)
    }

    /// The person was told of everything set aside up to the one numbered
    /// `last`, so later starts do not say it again.
    ///
    /// # Errors
    ///
    /// [`Error`]; it will be said again.
    pub fn seen(&mut self, last: i64, now: Stamp) -> Result<(), Error> {
        let (shape, tx) = self.begin()?;
        let mut told = Vec::new();
        shape.each(&tx, table::QUARANTINE, |raw| {
            if raw.rowid <= last && *raw.get("seen") == Value::Null {
                told.push(raw);
            }
            Ok(())
        })?;
        for raw in told {
            // A copy that was itself damaged keeps the checksum that says so.
            if raw.is_whole() {
                let mut cells = raw.cells.clone();
                cells.retain(|(name, _)| *name != "seen");
                cells.push(("seen", rows::integer(now.as_millis())));
                table::rewrite(&tx, &raw, cells)?;
            } else {
                let sql = "UPDATE quarantine SET seen = ?1 WHERE id = ?2";
                tx.execute(sql, [rows::whole(now.as_millis()), raw.rowid])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Copy the store into a new, checked, private file under `backups/`
    /// beside it, and return its path. Safe while the store is in use. The
    /// copy holds whatever the store holds, secrets included.
    ///
    /// Nothing is ever taken out of a copy. The name of a conversation that
    /// is no longer shared goes from the store, and stays in every copy made
    /// before: whoever wants it gone deletes those from `backups/`. The ones
    /// a server makes by itself ([`copy_each_day`]) are gone after some days.
    ///
    /// # Errors
    ///
    /// [`SnapshotError`]; the store is unchanged.
    pub fn snapshot(&self, label: &str) -> Result<PathBuf, SnapshotError> {
        snapshot(&self.path, &snapshot_dir(&self.path), label)
    }

    /// Where the store is.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn count(conn: &Connection, table: &str) -> Result<u64, Error> {
    let rows: i64 = conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
        row.get(0)
    })?;
    Ok(u64::try_from(rows).unwrap_or(0))
}
