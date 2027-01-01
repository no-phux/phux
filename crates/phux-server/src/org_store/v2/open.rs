//! Making the file, opening it, and keeping it whole beside its write-ahead
//! file.

use std::fs::DirBuilder;
use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};

use phux_core::Stamp;
use phux_core::block::Model;
use phux_work::snapshot::snapshot_dir;
use rusqlite::Connection;
use rusqlite::types::Value;

use super::creators::{self, Doubts};
use super::error::Error;
use super::log::{self, Log};
use super::mend::{self, Aside};
use super::read::{self, Meta};
use super::rows::PAST_ANY;
use super::schema::{self, FORMAT, Found, Lock, MIN_READER};
use super::table::{self, Shape};
use super::write::Db;
use super::{Opened, Seed, Store, backups, begin, count, data_version};

/// What is at a store's path.
enum There {
    Nothing,
    /// A store whose making was cut short: no part of it holds a record.
    Unfinished,
    Store(Connection),
}

/// Look, and change nothing.
fn look(path: &Path, log: Log) -> Result<There, Error> {
    let has_commits = !matches!(log, Log::Gone | Log::Whole { commits: false });
    match schema::find(path)? {
        Found::Other => return Err(Error::NotOurs(path.to_path_buf())),
        Found::Nothing if has_commits => {
            let why = "its main file is empty, and its write-ahead file is not";
            return Err(Error::damaged(why.to_owned()));
        }
        Found::Nothing => return Ok(There::Nothing),
        Found::Ours => {}
    }
    let conn = schema::connect(path)?;
    if read::is_finished(&conn)? {
        return Ok(There::Store(conn));
    }
    let objects: i64 =
        conn.query_row("SELECT COUNT(*) FROM sqlite_schema", [], |row| row.get(0))?;
    let pages: i64 = conn.pragma_query_value(None, "page_count", |row| row.get(0))?;
    if has_commits || objects > 0 || pages > 1 {
        return Err(Error::damaged("its tables are gone".to_owned()));
    }
    Ok(There::Unfinished)
}

/// SQLite makes an empty write-ahead file as soon as it looks at a store that
/// has none. Unless the store is then used, that has to go again: it would
/// hide that the real one is gone.
struct Traces<'a>(Option<&'a Path>);

impl<'a> Traces<'a> {
    fn watch(path: &'a Path, log: Log) -> Self {
        Self((log == Log::Gone).then_some(path))
    }

    fn keep(mut self) {
        self.0 = None;
    }
}

impl Drop for Traces<'_> {
    fn drop(&mut self) {
        let Some(path) = self.0 else {
            return;
        };
        let made = log::beside(path, "-wal");
        if made.metadata().is_ok_and(|made| made.len() == 0) {
            drop(std::fs::remove_file(made));
            drop(std::fs::remove_file(log::beside(path, "-shm")));
        }
    }
}

/// The name in `meta` of what the store's own file says about the
/// write-ahead file.
const LOG: &str = "log";
/// There is one, and it holds more than this file.
const LOG_FOLLOWS: &[u8] = b"follows";
/// Whoever reads this has read the write-ahead file too, or it was folded in.
const LOG_READ: &[u8] = b"read";

/// The write-ahead file is folded in when it is about this large.
const FOLD_BYTES: u64 = 4 * 1024 * 1024;

impl Store {
    /// [`Self::create`], without the offer of a backup.
    pub(super) fn make(path: &Path, seed: &Seed, now: Stamp) -> Result<Self, Error> {
        schema::check_place(path)?;
        if schema::find(path)? == Found::Other {
            return Err(Error::NotOurs(path.to_path_buf()));
        }
        let old = schema::old_store_beside(path).filter(|_| seed.migrated_from.is_none());
        if let Some(old) = old {
            return Err(Error::OnlyOld(old));
        }
        let model = Model::load(seed.rows.clone()).map_err(|broken| {
            let all: Vec<_> = broken.iter().map(ToString::to_string).collect();
            Error::Seed(all.join("; "))
        })?;
        let lock = Lock::take(path)?;
        let log = log::read(path)?;
        let traces = Traces::watch(path, log);
        if let There::Store(_) = look(path, log)? {
            return Err(Error::Exists(path.to_path_buf()));
        }
        traces.keep();
        let mut conn = schema::make(path)?;
        let data_version = data_version(&conn)?;
        let tx = begin(&mut conn, data_version, path)?;
        tx.execute_batch(schema::TABLES)?;
        schema::ensure_data(&tx)?;
        let shape = Shape::default();
        let db = Db {
            tx: &tx,
            shape: &shape,
            now,
        };
        let receipts = fill(&db, seed, &model)?;
        tx.commit()?;
        let mut store = Self {
            conn,
            path: path.to_path_buf(),
            lock,
            receipts,
            shape,
            fold_at: FOLD_BYTES,
            data_version,
        };
        // Until then all of it is in the write-ahead file alone, and losing
        // that would leave a file that looks like one never finished.
        if !store.fold()? {
            return Err(Error::InUse(path.to_path_buf()));
        }
        Ok(store)
    }

    /// [`Self::open`], without the offer of a backup.
    pub(super) fn read(path: &Path, now: Stamp) -> Result<Opened, Error> {
        Self::read_as(path, now, None, None)
    }

    /// [`Self::read`]. With `behind` it is a backup, and does not know what was
    /// given out since, as after a lost write-ahead file. The lock is taken,
    /// unless it is `held`.
    pub(super) fn read_as(
        path: &Path,
        now: Stamp,
        behind: Option<&Behind>,
        held: Option<Lock>,
    ) -> Result<Opened, Error> {
        schema::check_place(path)?;
        let none = |empty: fn(PathBuf) -> Error| {
            let old = schema::old_store_beside(path);
            old.map_or_else(|| empty(path.to_path_buf()), Error::OnlyOld)
        };
        // Without a lock file where there is no store of ours.
        if schema::find(path)? != Found::Ours {
            look(path, log::read(path)?)?;
            return Err(none(Error::Missing));
        }
        let lock = held.map_or_else(|| Lock::take(path), Ok)?;
        let log = log::read(path)?;
        let traces = Traces::watch(path, log);
        let mut conn = match look(path, log)? {
            There::Nothing => return Err(none(Error::Missing)),
            There::Unfinished => return Err(none(Error::Unfinished)),
            There::Store(conn) => conn,
        };
        // Nothing is written before it is known that this build may.
        let of_meta = Shape::of(&conn, &[table::META])?;
        Meta::read(&conn, &of_meta)?.check_reader()?;
        schema::ensure_data(&conn)?;
        let shape = Shape::read(&conn)?;
        let data_version = data_version(&conn)?;

        let tx = begin(&mut conn, data_version, path)?;
        let db = Db {
            tx: &tx,
            shape: &shape,
            now,
        };
        let before = db.last_shelved()?;
        if let Some(why) = read::check_pages(&db)? {
            let why = format!("an index was damaged, and is built anew: {why}");
            db.shelve("index", Value::Null, "{}".to_owned(), &why)?;
        }
        let meta = Meta::read(&tx, &shape)?;
        let lost = is_log_lost(log, &meta);
        if lost {
            shelve_log(&db, path, log)?;
        }
        let mut aside = Aside::default();
        let (mut rows, claimed) = read::everything(&tx, &shape, &meta, now, &mut aside)?;
        let lost = lost.then(Behind::default);
        let behind = behind.or(lost.as_ref());
        if let Some(behind) = behind {
            // Numbers may have been given out that nobody here knows of.
            let next = rows.next_alias.0.max(behind.next_alias);
            rows.next_alias.0 = next.saturating_add(behind.skip_aliases);
            db.put_next_alias(rows.next_alias)?;
        }
        let mut doubts = Doubts {
            all: behind.map(|behind| (behind.generation, behind.skip_generations)),
            ..Doubts::default()
        };
        doubts.note(&aside);
        let model = mend::load(db, rows, aside)?;
        creators::raise(&db, &model, doubts)?;
        let mended = db.last_shelved()? > before;
        let journal_seq = u64::from_be_bytes(meta.fixed("journal_seq")?);
        let receipts = count(&tx, "receipts")?;
        // Nothing written means nothing to sync.
        tx.commit()?;
        schema::keep_as_it_is(&conn, false)?;
        traces.keep();
        if schema::write_ahead(&conn)? {
            // Turning it on looks like somebody else's commit, and would hide
            // a real one. So all of it is read again.
            drop(conn);
            let again = Self::read_as(path, now, None, Some(lock))?;
            let mended = mended || again.mended;
            return Ok(Opened { mended, ..again });
        }
        let mut store = Self {
            conn,
            path: path.to_path_buf(),
            lock,
            receipts,
            shape,
            fold_at: FOLD_BYTES,
            data_version,
        };
        // From here on, losing the write-ahead file is noticed.
        store.fold()?;
        Ok(Opened {
            model,
            claimed,
            mended,
            unseen: read::quarantine(&store.conn, &store.shape, true)?,
            backups: backups(path),
            journal_seq,
            store,
        })
    }

    /// Move the write-ahead file into the store, and leave a word in the
    /// store that one follows. Whether nobody was in the way.
    pub(super) fn fold(&mut self) -> Result<bool, Error> {
        self.say_of_log(LOG_FOLLOWS)?;
        self.conn.busy_timeout(std::time::Duration::ZERO)?;
        let folded = self
            .conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                row.get::<_, i64>(0)
            });
        self.conn.busy_timeout(schema::BUSY)?;
        // This one stays in the write-ahead file until somebody folds that
        // in, whoever it is.
        self.say_of_log(LOG_READ)?;
        Ok(folded? == 0)
    }

    fn say_of_log(&mut self, word: &[u8]) -> Result<(), Error> {
        let (shape, tx) = self.begin()?;
        let now = Stamp(0);
        let db = Db {
            tx: &tx,
            shape,
            now,
        };
        db.put_meta(LOG, word)?;
        tx.commit()?;
        Ok(())
    }

    /// Fold with the next commit at the latest, so that what was erased is not
    /// left in the write-ahead file.
    pub(super) fn fold_soon(&mut self) {
        self.fold_at = 0;
        self.fold_if_large();
    }

    /// The commit is kept whatever becomes of this, so it reports nothing. A
    /// reader in the way puts it off until as much has come again.
    pub(super) fn fold_if_large(&mut self) {
        let log = log::beside(&self.path, "-wal").metadata();
        let size = log.map_or(0, |log| log.len());
        if size >= self.fold_at {
            let folded = self.fold().unwrap_or(false);
            // What had to be folded at once still has to be.
            let is_due = !folded && self.fold_at == 0;
            let next = if folded { 0 } else { size } + FOLD_BYTES;
            self.fold_at = if is_due { 0 } else { next };
        }
    }
}

/// Whether a store's write-ahead file does not hold what it did.
pub(super) fn is_log_lost(log: Log, meta: &Meta) -> bool {
    // One that says nothing of itself was never there, or is empty.
    let holds = matches!(log, Log::Whole { commits: true });
    log == Log::Damaged || (!holds && meta.get(LOG) == Some(LOG_FOLLOWS))
}

/// Where a store that does not know what was given out goes on: past the
/// highest number anyone knows of, and then further by as many as may have
/// been given out unseen.
#[derive(Debug)]
pub(super) struct Behind {
    /// The next number of the newest store there is.
    pub(super) next_alias: u32,
    /// The highest generation in it.
    pub(super) generation: u64,
    pub(super) skip_aliases: u32,
    pub(super) skip_generations: u64,
}

impl Default for Behind {
    /// Nothing else is known, and what is missing was done a moment ago.
    fn default() -> Self {
        Self {
            next_alias: 0,
            generation: 0,
            skip_aliases: 1_000,
            skip_generations: PAST_ANY,
        }
    }
}

/// Keep a write-ahead file that SQLite will not read to its end, before it
/// is written over.
fn shelve_log(db: &Db<'_>, path: &Path, log: Log) -> Result<(), Error> {
    let why = match log {
        // Emptied, or a crash came between folding it in and saying so: the
        // two look the same.
        Log::Whole { .. } => {
            "the write-ahead file is empty and should not be; what was done last may be missing"
        }
        _ => "the write-ahead file was lost or damaged; what was done last may be missing",
    };
    let kept = if log == Log::Damaged {
        let from = log::beside(path, "-wal");
        // A backup like any other: it holds whatever was in the store.
        let dir = snapshot_dir(path);
        let mut made = DirBuilder::new();
        made.recursive(true).mode(0o700).create(&dir)?;
        let to = dir.join(format!("damaged-{}.wal", db.now.as_millis()));
        std::fs::copy(from, &to)?;
        std::fs::File::open(&to)?.sync_all()?;
        Value::Text(to.display().to_string())
    } else {
        Value::Null
    };
    db.shelve("log", kept, "{}".to_owned(), why)
}

/// Everything in `seed`. Returns how many receipts.
fn fill(db: &Db<'_>, seed: &Seed, model: &Model) -> Result<u64, Error> {
    let rows = &seed.rows;
    db.put_meta("format", &FORMAT.to_be_bytes())?;
    db.put_meta("min_reader", &MIN_READER.to_be_bytes())?;
    db.put_meta("host", rows.host.as_bytes())?;
    db.put_meta("intake", rows.intake.as_bytes())?;
    db.put_meta("journal_seq", &seed.journal_seq.to_be_bytes())?;
    db.put_next_alias(rows.next_alias)?;
    if let Some(from) = &seed.migrated_from {
        db.put_meta("migrated_from", from.as_bytes())?;
    }
    rows.sessions.iter().try_for_each(|row| db.put(row))?;
    rows.tabs.iter().try_for_each(|row| db.put(row))?;
    rows.blocks.iter().try_for_each(|row| db.put(row))?;
    rows.closes.iter().try_for_each(|row| db.put(row))?;
    rows.owed.iter().try_for_each(|row| db.put(row))?;
    rows.stops.iter().try_for_each(|row| db.put(row))?;
    rows.externals.iter().try_for_each(|row| db.put(row))?;
    creators::first(db, model)?;
    for (block, payload) in &seed.payloads {
        db.put_payload(*block, payload)?;
    }
    for receipt in &rows.receipts {
        db.put_receipt(receipt)?;
    }
    for claimed in &seed.claimed {
        db.claim(claimed.operation, claimed.at)?;
    }
    count(db.tx, "receipts")
}
