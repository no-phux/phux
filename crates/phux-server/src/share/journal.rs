//! The change journal in one share's database.
//!
//! `changes` rows are the feed other machines read. A publish, a removal,
//! and a scan each append one row in the same transaction as the file
//! table, so the sequence only moves when the row is durable. Rows older
//! than seven days, and rows past the newest hundred thousand, are
//! dropped. A cursor that would skip a dropped row is expired.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use phux_protocol::share::path::SharePath;
use phux_protocol::share::{
    MAX_SHARE_CHANGES, ShareAnswer, ShareChange, ShareChangeOp, ShareScope,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use tokio::sync::Notify;

use super::db;

/// How long a row is kept.
#[allow(
    clippy::duration_suboptimal_units,
    reason = "Duration::from_days is not a stable const constructor yet"
)]
pub(super) const RETAIN_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// How many of the newest rows are kept when the age cap leaves more.
pub(super) const RETAIN_ROWS: i64 = 100_000;

pub(super) struct Hub {
    notify: Notify,
    /// Highest committed sequence. Waiters read this before taking a lock.
    head: AtomicU64,
}

static HUBS: Mutex<Option<HashMap<String, std::sync::Arc<Hub>>>> = Mutex::new(None);

fn hubs() -> std::sync::MutexGuard<'static, Option<HashMap<String, std::sync::Arc<Hub>>>> {
    HUBS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn hub(key: &str) -> std::sync::Arc<Hub> {
    let mut guard = hubs();
    let map = guard.get_or_insert_with(HashMap::new);
    let hub = map
        .entry(key.to_owned())
        .or_insert_with(|| {
            std::sync::Arc::new(Hub {
                notify: Notify::new(),
                head: AtomicU64::new(0),
            })
        })
        .clone();
    drop(guard);
    hub
}

/// Remember `head` without waking anyone. Opening a store does this so a
/// waiter can see rows that were committed before it subscribed.
pub(super) fn note_head(key: &str, head: u64) {
    let hub = hub(key);
    hub.head.fetch_max(head, Ordering::Release);
}

/// How many times one share was woken. A batched scan wakes once.
#[cfg(test)]
pub(super) fn pokes_for(key: &str) -> u64 {
    poke_counts()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(key)
        .copied()
        .unwrap_or(0)
}

#[cfg(test)]
fn poke_counts() -> &'static Mutex<HashMap<String, u64>> {
    static POKES: std::sync::LazyLock<Mutex<HashMap<String, u64>>> =
        std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
    &POKES
}

/// Wake only the waiters of `key`, after publishing `head`.
pub(super) fn poke(key: &str, head: u64) {
    #[cfg(test)]
    {
        *poke_counts()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(key.to_owned())
            .or_insert(0) += 1;
    }
    let hub = hub(key);
    hub.head.fetch_max(head, Ordering::Release);
    hub.notify.notify_waiters();
}

/// The notify for one share. Two keys do not share a notify.
pub(super) fn wake(key: &str) -> std::sync::Arc<Hub> {
    hub(key)
}

impl Hub {
    pub(super) fn head(&self) -> u64 {
        self.head.load(Ordering::Acquire)
    }

    pub(super) fn notified(&self) -> tokio::sync::futures::Notified<'_> {
        self.notify.notified()
    }
}

/// Create the journal tables. Safe to run on every open.
pub(super) fn migrate(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS changes (
           seq INTEGER PRIMARY KEY,
           path TEXT NOT NULL,
           op TEXT NOT NULL,
           rev INTEGER NOT NULL,
           sha256 TEXT NOT NULL,
           size INTEGER NOT NULL,
           actor_credential TEXT NOT NULL,
           ts INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS changes_ts ON changes(ts);
         CREATE TABLE IF NOT EXISTS scan_state (
           baselined INTEGER NOT NULL,
           incomplete INTEGER NOT NULL DEFAULT 0
         );
         INSERT INTO scan_state (baselined, incomplete)
           SELECT 0, 0 WHERE NOT EXISTS (SELECT 1 FROM scan_state);",
    )
    .map_err(|error| error.to_string())?;
    // Databases created before nanosecond stamps gain the columns. A second
    // open reports a duplicate column, which is the column already existing.
    let _ = conn.execute(
        "ALTER TABLE files ADD COLUMN mtime_ns INTEGER NOT NULL DEFAULT 0",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE files ADD COLUMN ctime_ns INTEGER NOT NULL DEFAULT 0",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE scan_state ADD COLUMN incomplete INTEGER NOT NULL DEFAULT 0",
        [],
    );
    Ok(())
}

/// A file the share is tracking.
pub(super) struct Tracked {
    pub rev: u64,
    pub sha256: String,
    pub size: u64,
    pub mtime_ns: i64,
    pub ctime_ns: i64,
}

/// One file a publish or a scan is recording.
pub(super) struct FileNote<'a> {
    pub path: &'a str,
    pub sha256: &'a str,
    pub size: u64,
    pub mtime: i64,
    pub mtime_ns: i64,
    pub ctime_ns: i64,
    pub ino: u64,
    pub actor: &'a str,
}

/// Who is reading the feed. This is the seam [`ChangePrincipal`] filters.
///
/// [`ChangePrincipal`]: crate::hub::adopt::share::ChangePrincipal
///
/// `Full` is only the owner principal on the local socket, and only when
/// `joined` is true. Every other caller is `Share`. An unknown or missing
/// principal has no scopes and sees nothing.
#[derive(Clone)]
pub(super) enum FeedLens {
    /// The owner on the local socket. `joined` is true only for that principal.
    Full { joined: bool },
    /// Scopes from the admitted principal. `joined` is `None` for an explicit
    /// share credential and `Some` for a full join.
    Share {
        scopes: Vec<ShareScope>,
        viewer: String,
        joined: Option<Vec<(String, phux_config::JoinedAccess)>>,
    },
}

impl FeedLens {
    pub(super) const fn owner() -> Self {
        Self::Full { joined: true }
    }

    /// `local_owner` is the explicit owner principal on the local socket.
    /// Anything else fails closed, including a missing principal and a scope
    /// string that is not a share grant.
    pub(super) fn from_principal(viewer: &str, scopes: &[String], local_owner: bool) -> Self {
        if local_owner {
            return Self::Full { joined: true };
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| {
                i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
            });
        let parsed = scopes
            .iter()
            .filter_map(|scope| ShareScope::parse(scope).ok())
            .filter(|scope| scope.is_current_at(now))
            .collect();
        Self::Share {
            scopes: parsed,
            viewer: viewer.to_owned(),
            joined: None,
        }
    }

    /// Credential id to show, or `None` when the row is withheld.
    /// The decision is [`visible_change`] for a share principal.
    ///
    /// [`visible_change`]: crate::hub::adopt::share::visible_change
    fn reveal(&self, share: &str, path: &str, actor: &str) -> Option<String> {
        match self {
            Self::Full { joined: true } => Some(actor.to_owned()),
            Self::Full { joined: false } => None,
            Self::Share {
                scopes,
                viewer,
                joined,
            } => {
                let principal = crate::hub::adopt::share::ChangePrincipal::admitted(
                    viewer.clone(),
                    scopes.clone(),
                    joined.clone(),
                );
                let row = crate::hub::adopt::share::ChangeRow {
                    share: share.to_owned(),
                    path: path.to_owned(),
                    actor_credential: actor.to_owned(),
                };
                crate::hub::adopt::share::visible_change(&principal, row)
                    .map(|row| row.actor_credential)
            }
        }
    }
}

/// Whether the scanner has finished one complete pass.
pub(super) fn baselined(conn: &Connection) -> Result<bool, String> {
    let value: i64 = conn
        .query_row("SELECT baselined FROM scan_state", [], |row| row.get(0))
        .map_err(|error| error.to_string())?;
    Ok(value != 0)
}

/// Remember that a complete scan has based the file table.
pub(super) fn set_baselined(conn: &Connection) -> Result<(), String> {
    conn.execute("UPDATE scan_state SET baselined = 1", [])
        .map(|_rows| ())
        .map_err(|error| error.to_string())
}

/// Record a publish. The revision is one past the row already stored, or
/// one when the path is new.
pub(super) fn published(
    conn: &mut Connection,
    key: &str,
    note: &FileNote<'_>,
) -> Result<(u64, u64), String> {
    if SharePath::parse(note.path).is_err() {
        return Err("path".to_owned());
    }
    let tx = immediate(conn)?;
    let previous = db::file(&tx, note.path)?;
    let rev = previous.as_ref().map_or(1, |row| row.rev.saturating_add(1));
    let op = if previous.is_some() {
        ShareChangeOp::Write
    } else {
        ShareChangeOp::Create
    };
    db::upsert_file(
        &tx,
        &db::FileStamp {
            path: note.path,
            rev,
            sha256: note.sha256,
            size: note.size,
            mtime: note.mtime,
            mtime_ns: note.mtime_ns,
            ctime_ns: note.ctime_ns,
            ino: note.ino,
        },
    )?;
    db::clear_staged(&tx, note.path)?;
    let seq = append(&tx, note.path, op, rev, note.sha256, note.size, note.actor)?;
    retain_count(&tx)?;
    tx.commit().map_err(|error| error.to_string())?;
    poke(key, seq);
    Ok((rev, seq))
}

/// Record a removal. The row keeps the revision, digest, and size the
/// file table had, so a reader can see what went away.
pub(super) fn removed(
    conn: &mut Connection,
    key: &str,
    path: &str,
    actor: &str,
) -> Result<u64, String> {
    if SharePath::parse(path).is_err() {
        return Err("path".to_owned());
    }
    let tx = immediate(conn)?;
    let previous = tracked_one(&tx, path)?;
    db::delete_file(&tx, path)?;
    db::clear_staged(&tx, path)?;
    let (rev, sha256, size) =
        previous.map_or((0, String::new(), 0), |row| (row.rev, row.sha256, row.size));
    let seq = append(&tx, path, ShareChangeOp::Rm, rev, &sha256, size, actor)?;
    retain_count(&tx)?;
    tx.commit().map_err(|error| error.to_string())?;
    poke(key, seq);
    Ok(seq)
}

/// Put a file in the table without a journal row. The first scan uses
/// this for files phux did not write and had never recorded.
pub(super) fn remember(conn: &Connection, file: &db::FileStamp<'_>) -> Result<(), String> {
    if SharePath::parse(file.path).is_err() {
        return Ok(());
    }
    db::upsert_file(conn, file)
}

pub(super) fn append_change(
    conn: &Connection,
    path: &str,
    op: ShareChangeOp,
    rev: u64,
    sha256: &str,
    size: u64,
    actor: &str,
) -> Result<u64, String> {
    append(conn, path, op, rev, sha256, size, actor)
}

pub(super) fn retain_now(conn: &Connection) -> Result<(), String> {
    retain_count(conn)
}

/// Every tracked file, keyed by its share-relative path.
pub(super) fn tracked(conn: &Connection) -> Result<HashMap<String, Tracked>, String> {
    let mut statement = conn
        .prepare("SELECT path, rev, sha256, size, mtime_ns, ctime_ns FROM files")
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                Tracked {
                    rev: as_u64(row.get(1)?),
                    sha256: row.get(2)?,
                    size: as_u64(row.get(3)?),
                    mtime_ns: row.get::<_, i64>(4)?,
                    ctime_ns: row.get::<_, i64>(5)?,
                },
            ))
        })
        .map_err(|error| error.to_string())?;
    let mut out = HashMap::new();
    for row in rows {
        let (path, tracked) = row.map_err(|error| error.to_string())?;
        out.insert(path, tracked);
    }
    Ok(out)
}

/// Rows after `after`, or [`ShareAnswer::CursorExpired`] when `after` skips
/// a row that has already been dropped.
/// Read the feed. The transaction is deferred, so it does not take the
/// write lock and it does not delete old rows.
/// When set, a feed read sleeps on the calling thread. The runtime test
/// uses this to show the read is not on the server's main loop.
#[cfg(test)]
pub(super) static BLOCK_READ: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(super) fn poll_read(
    conn: &mut Connection,
    after: u64,
    limit: u32,
    lens: &FeedLens,
    share: &str,
) -> Result<ShareAnswer, String> {
    #[cfg(test)]
    if BLOCK_READ.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(250));
    }
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Deferred)
        .map_err(|error| error.to_string())?;
    let answer = read_changes(&tx, after, limit, lens, share)?;
    tx.commit().map_err(|error| error.to_string())?;
    Ok(answer)
}

/// Whether `ls` should say the share has a finished scan.
pub(super) fn listing_baselined(conn: &Connection) -> bool {
    baselined(conn).unwrap_or(false) && !incomplete(conn)
}

pub(super) fn incomplete(conn: &Connection) -> bool {
    let value: Result<i64, _> =
        conn.query_row("SELECT incomplete FROM scan_state", [], |row| row.get(0));
    value.unwrap_or(0) != 0
}

pub(super) fn set_incomplete(conn: &Connection, incomplete: bool) -> Result<(), String> {
    conn.execute(
        "UPDATE scan_state SET incomplete = ?1",
        [i64::from(incomplete)],
    )
    .map(|_rows| ())
    .map_err(|error| error.to_string())
}

pub(super) fn tracked_one(conn: &Connection, path: &str) -> Result<Option<Tracked>, String> {
    conn.query_row(
        "SELECT rev, sha256, size, mtime_ns, ctime_ns FROM files WHERE path = ?1",
        [path],
        |row| {
            Ok(Tracked {
                rev: as_u64(row.get(0)?),
                sha256: row.get(1)?,
                size: as_u64(row.get(2)?),
                mtime_ns: row.get::<_, i64>(3)?,
                ctime_ns: row.get::<_, i64>(4)?,
            })
        },
    )
    .optional()
    .map_err(|error| error.to_string())
}

fn append(
    conn: &Connection,
    path: &str,
    op: ShareChangeOp,
    rev: u64,
    sha256: &str,
    size: u64,
    actor: &str,
) -> Result<u64, String> {
    let seq = db::bump(conn)?;
    conn.execute(
        "INSERT INTO changes (seq, path, op, rev, sha256, size, actor_credential, ts)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            as_i64(seq),
            path,
            op.as_str(),
            as_i64(rev),
            sha256,
            as_i64(size),
            actor,
            now_ms()
        ],
    )
    .map_err(|error| error.to_string())?;
    Ok(seq)
}

fn read_changes(
    conn: &Connection,
    after: u64,
    limit: u32,
    lens: &FeedLens,
    share: &str,
) -> Result<ShareAnswer, String> {
    let oldest = min_seq(conn)?;
    let head = db::seq(conn)?;
    if after > head {
        return Ok(ShareAnswer::CursorExpired {
            oldest: oldest.unwrap_or(head),
        });
    }
    if let Some(oldest) = oldest {
        if after.saturating_add(1) < oldest {
            return Ok(ShareAnswer::CursorExpired { oldest });
        }
    } else if head > 0 && after < head {
        return Ok(ShareAnswer::CursorExpired { oldest: head });
    }
    let (changes, cursor) = collect(conn, after, limit, lens, share)?;
    Ok(ShareAnswer::Changes { changes, cursor })
}

fn collect(
    conn: &Connection,
    after: u64,
    limit: u32,
    lens: &FeedLens,
    share: &str,
) -> Result<(Vec<ShareChange>, u64), String> {
    let limit = limit.min(MAX_SHARE_CHANGES);
    let page = usize::try_from(limit).unwrap_or(0);
    if page == 0 {
        return Ok((Vec::new(), after));
    }
    let mut statement = conn
        .prepare(
            "SELECT seq, path, op, rev, sha256, size, actor_credential, ts
             FROM changes WHERE seq > ?1 ORDER BY seq ASC LIMIT ?2",
        )
        .map_err(|error| error.to_string())?;
    let mut cursor = after;
    let mut out = Vec::new();
    loop {
        let mut fetched = Vec::new();
        let rows = statement
            .query_map(
                params![as_i64(cursor), i64::try_from(page).unwrap_or(0)],
                |row| {
                    Ok((
                        as_u64(row.get(0)?),
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        as_u64(row.get(3)?),
                        row.get::<_, String>(4)?,
                        as_u64(row.get(5)?),
                        row.get::<_, String>(6)?,
                        row.get::<_, i64>(7)?,
                    ))
                },
            )
            .map_err(|error| error.to_string())?;
        for row in rows {
            fetched.push(row.map_err(|error| error.to_string())?);
        }
        let n = fetched.len();
        let mut visible = 0usize;
        for (seq, path, op, rev, sha256, size, actor, ts) in fetched {
            if out.len() >= page {
                break;
            }
            cursor = seq;
            let Ok(parsed) = SharePath::parse(&path) else {
                continue;
            };
            let Some(op) = ShareChangeOp::parse(&op) else {
                continue;
            };
            let Some(actor_credential) = lens.reveal(share, parsed.as_str(), &actor) else {
                continue;
            };
            visible += 1;
            out.push(ShareChange {
                seq,
                path,
                op,
                rev,
                sha256,
                size,
                actor_credential,
                ts,
            });
        }
        // A page whose rows are all withheld still moves `cursor`.
        if out.len() >= page || n < page || visible == 0 {
            break;
        }
    }
    Ok((out, cursor))
}

fn min_seq(conn: &Connection) -> Result<Option<u64>, String> {
    // `MIN` returns one row whose value is NULL when the table is empty.
    let value: Option<i64> = conn
        .query_row("SELECT MIN(seq) FROM changes", [], |row| row.get(0))
        .map_err(|error| error.to_string())?;
    Ok(value.map(as_u64))
}

fn retain_count(conn: &Connection) -> Result<(), String> {
    let cutoff = now_ms().saturating_sub(retain_ms());
    conn.execute("DELETE FROM changes WHERE ts < ?1", [cutoff])
        .map_err(|error| error.to_string())?;
    let head = db::seq(conn)?;
    let cap = u64::try_from(RETAIN_ROWS).unwrap_or(0);
    if head > cap {
        conn.execute("DELETE FROM changes WHERE seq <= ?1", [as_i64(head - cap)])
            .map(|_rows| ())
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn immediate(conn: &mut Connection) -> Result<rusqlite::Transaction<'_>, String> {
    conn.transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

fn retain_ms() -> i64 {
    i64::try_from(RETAIN_FOR.as_millis()).unwrap_or(i64::MAX)
}

fn as_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn as_u64(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "journal_tests.rs"]
mod tests;
