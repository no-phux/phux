//! The 2.0 store: one host's [`Model`] in one SQLite file, `v2.sqlite3`.
//!
//! Nothing that runs uses it yet. It is compiled only with the `line2`
//! feature, it refuses every place where a 1.x phux keeps its state, and it
//! knows its own files by a mark in their first bytes, so it can never open a
//! 1.x store. Opening never converts one either.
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
//! Columns a newer build added keep their values. A row that can't be read is
//! moved to `quarantine` as it was ([`SetAside`]).

mod creators;
mod error;
mod mend;
mod read;
mod rows;
mod schema;
mod write;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bytes::Bytes;
use phux_core::Stamp;
use phux_core::block::{BlockKey, Kept, Model, Opaque, Payload, Rows, Run, Transition, read_row};
use phux_work::snapshot::{SnapshotError, snapshot, snapshot_dir};
use rusqlite::{Connection, OptionalExtension as _, Transaction, TransactionBehavior};

pub use creators::{Creator, Registration};
pub use error::Error;
pub use mend::SetAside;
pub use read::Claimed;
pub use schema::{FORMAT, MIN_READER, READS};
pub use write::Beside;

use schema::{Found, Lock};

/// How long a receipt is kept. Memory must forget what the store forgets:
/// [`Model::prune_receipts`] with this and [`RECEIPT_CAP`].
pub const RECEIPT_HORIZON_MS: u64 = super::RECEIPT_HORIZON_MS;

/// The most receipts kept.
pub const RECEIPT_CAP: usize = super::RECEIPT_CAP;

/// An open 2.0 store. It holds the store's lock until it drops.
#[derive(Debug)]
pub struct Store {
    conn: Connection,
    path: PathBuf,
    _lock: Lock,
    /// Rows in `receipts`, so that keeping to the most allowed is not a scan
    /// on every commit.
    receipts: u64,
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
    /// Whether rows had to be set aside or repaired. [`Store::set_aside`]
    /// lists them; tell the person.
    pub mended: bool,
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
    /// Where converted records came from, for a person to read.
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

impl Store {
    /// Make the store at `path` and put everything in `seed` into it, all in
    /// one commit. What it refuses to hold again, it refuses here.
    ///
    /// The directory must exist. A file whose making was cut short is made
    /// again.
    ///
    /// # Errors
    ///
    /// [`Error`]; there is no store at `path`, or the one that was.
    pub fn create(path: &Path, seed: &Seed, now: Stamp) -> Result<Self, Error> {
        schema::check_place(path)?;
        let found = schema::find(path)?;
        if found == Found::Other {
            return Err(Error::NotOurs(path.to_path_buf()));
        }
        let model = Model::load(seed.rows.clone()).map_err(|broken| {
            let all: Vec<_> = broken.iter().map(ToString::to_string).collect();
            Error::Damaged(all.join("; "))
        })?;
        let lock = Lock::take(path)?;
        // Look before writing: a store that is there stays as it is.
        if found == Found::Ours && read::is_finished(&schema::connect(path)?)? {
            return Err(Error::Exists(path.to_path_buf()));
        }
        let mut conn = schema::make(path)?;
        let data_version = data_version(&conn)?;
        let tx = begin(&mut conn, data_version, path)?;
        let receipts = fill(&tx, seed, now)?;
        creators::raise(&tx, &model, now)?;
        tx.commit()?;
        Ok(Self {
            conn,
            path: path.to_path_buf(),
            _lock: lock,
            receipts,
            data_version,
        })
    }

    /// Open the store at `path` and read it. Rows that can't be used are set
    /// aside and never stop the rest.
    ///
    /// # Errors
    ///
    /// [`Error`]. [`Error::Missing`] and [`Error::Unfinished`] are the only
    /// ones after which [`Self::create`] is right.
    pub fn open(path: &Path, now: Stamp) -> Result<Opened, Error> {
        schema::check_place(path)?;
        match schema::find(path)? {
            Found::Ours => {}
            Found::Other => return Err(Error::NotOurs(path.to_path_buf())),
            Found::Nothing => {
                let old = schema::old_store_beside(path);
                return Err(old.map_or_else(|| Error::Missing(path.to_path_buf()), Error::OnlyOld));
            }
        }
        let lock = Lock::take(path)?;
        let mut conn = schema::connect(path)?;
        if !read::is_finished(&conn)? {
            return Err(Error::Unfinished(path.to_path_buf()));
        }
        read::check_reader(&conn)?;
        schema::keep_as_it_is(&conn, false)?;
        let data_version = data_version(&conn)?;

        let tx = begin(&mut conn, data_version, path)?;
        let mut aside = mend::Aside::default();
        let (rows, claimed) = read::everything(&tx, now, &mut aside)?;
        let (model, mut mended) = mend::load(&tx, rows, aside, now)?;
        mended |= creators::raise(&tx, &model, now)?;
        let journal_seq = u64::from_be_bytes(read::fixed(&tx, "journal_seq")?);
        let receipts = count(&tx, "receipts")?;
        // Nothing written means nothing to sync.
        tx.commit()?;
        let store = Self {
            conn,
            path: path.to_path_buf(),
            _lock: lock,
            receipts,
            data_version,
        };
        Ok(Opened {
            store,
            model,
            claimed,
            mended,
            journal_seq,
        })
    }

    fn begin(&mut self) -> Result<Transaction<'_>, Error> {
        begin(&mut self.conn, self.data_version, &self.path)
    }

    /// Write everything one request changed. It is on disk when this returns.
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
        let mut receipts = self.receipts;
        let tx = self.begin()?;
        for delta in &transition.deltas {
            receipts += write::apply(&tx, delta, beside, now)?;
        }
        if let Some(receipt) = &transition.receipt {
            receipts += write::put_receipt(&tx, receipt)?;
        }
        write::put_meta(&tx, "journal_seq", &journal_seq.to_be_bytes())?;
        let receipts = write::prune(&tx, now, receipts)?;
        tx.commit()?;
        self.receipts = receipts;
        Ok(())
    }

    /// What a block's creator stored for it. Only for that creator.
    ///
    /// # Errors
    ///
    /// [`Error`] when the store can't be read.
    pub fn payload(&self, block: BlockKey) -> Result<Option<Payload>, Error> {
        let opaque = |format: String, bytes: Vec<u8>| Opaque {
            format: format.into(),
            bytes: Bytes::from(bytes),
        };
        let found = self
            .conn
            .prepare_cached(
                "SELECT options_format, options, saved_format, saved FROM payloads WHERE block = ?1",
            )?
            .query_row([block.as_bytes().as_slice()], |row| {
                let saved: (Option<String>, Option<Vec<u8>>) = (row.get(2)?, row.get(3)?);
                Ok(Payload {
                    options: opaque(row.get(0)?, row.get(1)?),
                    saved: saved.0.zip(saved.1).map(|(format, bytes)| opaque(format, bytes)),
                })
            })
            .optional()?;
        Ok(found)
    }

    /// A block's earlier runs, first to last. The one it has now is in its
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

    /// Every row ever set aside, oldest first. Nothing deletes one.
    ///
    /// # Errors
    ///
    /// [`Error`] when the store can't be read.
    pub fn set_aside(&self) -> Result<Vec<SetAside>, Error> {
        read::quarantine(&self.conn)
    }

    /// Copy the store into a new, checked, private file under `backups/`
    /// beside it, and return its path. Safe while the store is in use. The
    /// copy holds whatever the store holds, secrets included.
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

/// The tables and everything in `seed`. Returns how many receipts.
fn fill(tx: &Transaction<'_>, seed: &Seed, now: Stamp) -> Result<u64, Error> {
    let rows = &seed.rows;
    tx.execute_batch(schema::TABLES)?;
    write::put_meta(tx, "format", &FORMAT.to_be_bytes())?;
    write::put_meta(tx, "min_reader", &MIN_READER.to_be_bytes())?;
    write::put_meta(tx, "host", rows.host.as_bytes())?;
    write::put_meta(tx, "intake", rows.intake.as_bytes())?;
    write::put_meta(tx, "journal_seq", &seed.journal_seq.to_be_bytes())?;
    write::put_next_alias(tx, rows.next_alias)?;
    if let Some(from) = &seed.migrated_from {
        write::put_meta(tx, "migrated_from", from.as_bytes())?;
    }
    rows.sessions
        .iter()
        .try_for_each(|row| rows::put(tx, row))?;
    rows.tabs.iter().try_for_each(|row| rows::put(tx, row))?;
    for block in &rows.blocks {
        rows::put(tx, block)?;
        write::see_creator(tx, block.made_by.creator.as_str(), now)?;
    }
    rows.closes.iter().try_for_each(|row| rows::put(tx, row))?;
    rows.owed.iter().try_for_each(|row| rows::put(tx, row))?;
    rows.stops.iter().try_for_each(|row| rows::put(tx, row))?;
    rows.externals
        .iter()
        .try_for_each(|row| rows::put(tx, row))?;
    for (block, payload) in &seed.payloads {
        write::put_payload(tx, *block, payload)?;
    }
    for receipt in &rows.receipts {
        write::put_receipt(tx, receipt)?;
    }
    for claimed in &seed.claimed {
        // No receipt reads as `null`, so the id stays used and unanswered.
        write::exec(
            tx,
            "INSERT INTO receipts (operation, at, receipt) VALUES (?1, ?2, 'null')
             ON CONFLICT(operation) DO NOTHING",
            rusqlite::params![
                claimed.operation.as_bytes().as_slice(),
                rows::whole(claimed.at.as_millis())
            ],
        )?;
    }
    count(tx, "receipts")
}
