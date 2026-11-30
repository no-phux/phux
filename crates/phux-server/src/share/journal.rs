//! The change journal in one share's database.
//!
//! `changes` rows are the feed other machines read. A publish, a removal,
//! and a scan each append one row in the same transaction as the file
//! table, so the sequence only moves when the row is durable. Rows older
//! than seven days, and rows past the newest hundred thousand, are
//! dropped. A cursor that would skip a dropped row is expired.

use std::collections::HashMap;
use std::time::Duration;

use phux_protocol::share::path::SharePath;
use phux_protocol::share::{ShareAnswer, ShareChange, ShareChangeOp};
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

static WAKE: Notify = Notify::const_new();

/// Wake every change-feed wait. The waiter re-reads its own database, so
/// one notify serves every share.
pub(super) fn poke() {
    WAKE.notify_waiters();
}

/// The notify a long-poll registers on before it looks again.
pub(super) fn wake() -> &'static Notify {
    &WAKE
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
           baselined INTEGER NOT NULL
         );
         INSERT INTO scan_state (baselined)
           SELECT 0 WHERE NOT EXISTS (SELECT 1 FROM scan_state);",
    )
    .map_err(|error| error.to_string())
}

/// A file the share is tracking.
pub(super) struct Tracked {
    pub rev: u64,
    pub sha256: String,
    pub size: u64,
    pub mtime: i64,
    pub ino: u64,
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
    path: &str,
    sha256: &str,
    size: u64,
    mtime: i64,
    ino: u64,
    actor: &str,
) -> Result<(u64, u64), String> {
    if SharePath::parse(path).is_err() {
        return Err("path".to_owned());
    }
    let tx = immediate(conn)?;
    let previous = db::file(&tx, path)?;
    let rev = previous.as_ref().map_or(1, |row| row.rev.saturating_add(1));
    let op = if previous.is_some() {
        ShareChangeOp::Write
    } else {
        ShareChangeOp::Create
    };
    db::upsert_file(&tx, path, rev, sha256, size, mtime, ino)?;
    db::clear_staged(&tx, path)?;
    let seq = append(&tx, path, op, rev, sha256, size, actor)?;
    tx.commit().map_err(|error| error.to_string())?;
    poke();
    Ok((rev, seq))
}

/// Record a removal. The row keeps the revision, digest, and size the
/// file table had, so a reader can see what went away.
pub(super) fn removed(conn: &mut Connection, path: &str, actor: &str) -> Result<u64, String> {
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
    tx.commit().map_err(|error| error.to_string())?;
    poke();
    Ok(seq)
}

/// One file the scanner compared with the file table.
pub(super) struct Observed<'a> {
    /// Share-relative path.
    pub path: &'a str,
    /// Revision to store.
    pub rev: u64,
    /// Hex SHA-256, or empty when the file was not hashed.
    pub sha256: &'a str,
    /// Byte size. Zero when the file is gone.
    pub size: u64,
    /// Modification time, seconds since the Unix epoch.
    pub mtime: i64,
    /// Inode number.
    pub ino: u64,
    /// The file is still in the tree.
    pub present: bool,
}

/// Record a change the scanner noticed, and update the file table to match.
pub(super) fn external(conn: &mut Connection, observed: &Observed<'_>) -> Result<u64, String> {
    if SharePath::parse(observed.path).is_err() {
        return Err("path".to_owned());
    }
    let tx = immediate(conn)?;
    if observed.present {
        db::upsert_file(
            &tx,
            observed.path,
            observed.rev,
            observed.sha256,
            observed.size,
            observed.mtime,
            observed.ino,
        )?;
    } else {
        db::delete_file(&tx, observed.path)?;
    }
    let seq = append(
        &tx,
        observed.path,
        ShareChangeOp::External,
        observed.rev,
        observed.sha256,
        observed.size,
        "",
    )?;
    tx.commit().map_err(|error| error.to_string())?;
    poke();
    Ok(seq)
}

/// Put a file in the table without a journal row. The first scan uses
/// this for files phux did not write and had never recorded.
pub(super) fn remember(
    conn: &Connection,
    path: &str,
    rev: u64,
    sha256: &str,
    size: u64,
    mtime: i64,
    ino: u64,
) -> Result<(), String> {
    if SharePath::parse(path).is_err() {
        return Ok(());
    }
    db::upsert_file(conn, path, rev, sha256, size, mtime, ino)
}

/// Every tracked file, keyed by its share-relative path.
pub(super) fn tracked(conn: &Connection) -> Result<HashMap<String, Tracked>, String> {
    let mut statement = conn
        .prepare("SELECT path, rev, sha256, size, mtime, ino FROM files")
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                Tracked {
                    rev: as_u64(row.get(1)?),
                    sha256: row.get(2)?,
                    size: as_u64(row.get(3)?),
                    mtime: row.get(4)?,
                    ino: as_u64(row.get(5)?),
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
pub(super) fn poll(conn: &mut Connection, after: u64, limit: u32) -> Result<ShareAnswer, String> {
    let tx = immediate(conn)?;
    retain(&tx, now_ms(), retain_ms(), RETAIN_ROWS)?;
    let answer = read_changes(&tx, after, limit)?;
    tx.commit().map_err(|error| error.to_string())?;
    Ok(answer)
}

fn tracked_one(conn: &Connection, path: &str) -> Result<Option<Tracked>, String> {
    conn.query_row(
        "SELECT rev, sha256, size, mtime, ino FROM files WHERE path = ?1",
        [path],
        |row| {
            Ok(Tracked {
                rev: as_u64(row.get(0)?),
                sha256: row.get(1)?,
                size: as_u64(row.get(2)?),
                mtime: row.get(3)?,
                ino: as_u64(row.get(4)?),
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
    retain(conn, now_ms(), retain_ms(), RETAIN_ROWS)?;
    Ok(seq)
}

fn read_changes(conn: &Connection, after: u64, limit: u32) -> Result<ShareAnswer, String> {
    let oldest = min_seq(conn)?;
    let head = db::seq(conn)?;
    if let Some(oldest) = oldest {
        if after.saturating_add(1) < oldest {
            return Ok(ShareAnswer::CursorExpired { oldest });
        }
    } else if head > 0 && after < head {
        return Ok(ShareAnswer::CursorExpired { oldest: head });
    }
    Ok(ShareAnswer::Changes {
        changes: collect(conn, after, limit)?,
    })
}

fn collect(conn: &Connection, after: u64, limit: u32) -> Result<Vec<ShareChange>, String> {
    let limit = usize::try_from(limit).unwrap_or(0);
    if limit == 0 {
        return Ok(Vec::new());
    }
    let mut statement = conn
        .prepare(
            "SELECT seq, path, op, rev, sha256, size, actor_credential, ts
             FROM changes WHERE seq > ?1 ORDER BY seq ASC",
        )
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map(params![as_i64(after)], |row| {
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
        })
        .map_err(|error| error.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        let (seq, path, op, rev, sha256, size, actor, ts) =
            row.map_err(|error| error.to_string())?;
        if out.len() >= limit {
            break;
        }
        // A path that is not inside the share, including `.git` and
        // `.phux-share`, is never handed back.
        if SharePath::parse(&path).is_err() {
            continue;
        }
        let Some(op) = ShareChangeOp::parse(&op) else {
            continue;
        };
        out.push(ShareChange {
            seq,
            path,
            op,
            rev,
            sha256,
            size,
            actor_credential: actor,
            ts,
        });
    }
    Ok(out)
}

fn min_seq(conn: &Connection) -> Result<Option<u64>, String> {
    // `MIN` returns one row whose value is NULL when the table is empty.
    let value: Option<i64> = conn
        .query_row("SELECT MIN(seq) FROM changes", [], |row| row.get(0))
        .map_err(|error| error.to_string())?;
    Ok(value.map(as_u64))
}

fn retain(conn: &Connection, now: i64, age_ms: i64, max_rows: i64) -> Result<(), String> {
    let cutoff = now.saturating_sub(age_ms);
    conn.execute("DELETE FROM changes WHERE ts < ?1", [cutoff])
        .map_err(|error| error.to_string())?;
    let boundary: Option<i64> = conn
        .query_row(
            "SELECT seq FROM changes ORDER BY seq DESC LIMIT 1 OFFSET ?1",
            [max_rows],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    if let Some(boundary) = boundary {
        conn.execute("DELETE FROM changes WHERE seq <= ?1", [boundary])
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
mod tests {
    use super::*;

    fn connection() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE meta (seq INTEGER NOT NULL);
             INSERT INTO meta (seq) VALUES (0);
             CREATE TABLE files (
               path TEXT PRIMARY KEY,
               rev INTEGER NOT NULL,
               sha256 TEXT NOT NULL,
               size INTEGER NOT NULL,
               mtime INTEGER NOT NULL,
               ino INTEGER NOT NULL
             );
             CREATE TABLE staging (
               path TEXT PRIMARY KEY,
               bytes BLOB NOT NULL,
               if_absent INTEGER NOT NULL
             );",
        )
        .unwrap();
        migrate(&conn).unwrap();
        conn
    }

    #[test]
    fn retention_keeps_the_smaller_of_age_and_count() {
        assert_eq!(RETAIN_FOR.as_secs(), 7 * 24 * 60 * 60);
        assert_eq!(RETAIN_ROWS, 100_000);
        let mut conn = connection();
        for index in 1..=5 {
            published(&mut conn, &format!("f{index}"), "aa", 1, 0, 1, "actor").unwrap();
        }
        retain(&conn, now_ms(), retain_ms(), 2).unwrap();
        assert_eq!(
            poll(&mut conn, 0, 10).unwrap(),
            ShareAnswer::CursorExpired { oldest: 4 }
        );
        let ShareAnswer::Changes { changes } = poll(&mut conn, 3, 10).unwrap() else {
            panic!("a cursor on the oldest remaining row is live");
        };
        let seqs: Vec<_> = changes.iter().map(|change| change.seq).collect();
        assert_eq!(seqs, vec![4, 5]);
    }

    #[test]
    fn an_aged_out_cursor_is_expired() {
        let mut conn = connection();
        published(&mut conn, "note", "aa", 1, 0, 1, "actor").unwrap();
        conn.execute(
            "UPDATE changes SET ts = ?1",
            [now_ms() - retain_ms() - 1_000],
        )
        .unwrap();
        let answer = poll(&mut conn, 0, 10).unwrap();
        assert_eq!(answer, ShareAnswer::CursorExpired { oldest: 1 });
        let caught_up = poll(&mut conn, 1, 10).unwrap();
        assert_eq!(
            caught_up,
            ShareAnswer::Changes {
                changes: Vec::new()
            }
        );
    }

    #[test]
    fn a_cursor_just_before_the_oldest_row_is_live() {
        let mut conn = connection();
        for name in ["a", "b", "c"] {
            published(&mut conn, name, "aa", 1, 0, 1, "actor").unwrap();
        }
        conn.execute("DELETE FROM changes WHERE seq = 1", [])
            .unwrap();
        let ShareAnswer::Changes { changes } = poll(&mut conn, 1, 10).unwrap() else {
            panic!("the next row is still there");
        };
        assert_eq!(changes[0].seq, 2);
        assert!(matches!(
            poll(&mut conn, 0, 10).unwrap(),
            ShareAnswer::CursorExpired { oldest: 2 }
        ));
    }

    #[test]
    fn the_feed_drops_paths_outside_the_share() {
        let mut conn = connection();
        published(&mut conn, "note", "aa", 3, 0, 1, "owner").unwrap();
        let now = now_ms();
        for (seq, path) in [
            (2_i64, ".git/config"),
            (3, ".GIT/HEAD"),
            (4, "git~1/x"),
            (5, ".phux-share/secret"),
            (6, ".PHUX-SHARE"),
            (7, "../etc/passwd"),
            (8, "/etc/passwd"),
        ] {
            conn.execute(
                "INSERT INTO changes (seq, path, op, rev, sha256, size, actor_credential, ts)
                 VALUES (?1, ?2, 'create', 1, '', 0, 'intruder', ?3)",
                params![seq, path, now],
            )
            .unwrap();
        }
        conn.execute("UPDATE meta SET seq = 8", []).unwrap();
        let ShareAnswer::Changes { changes } = poll(&mut conn, 0, 100).unwrap() else {
            panic!("the real row is still inside the window");
        };
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, "note");
        assert_eq!(changes[0].actor_credential, "owner");
        assert!(changes.iter().all(|change| {
            !change.path.contains(".git")
                && !change.path.to_ascii_lowercase().contains(".phux-share")
                && !change.path.starts_with('/')
                && !change.path.contains("..")
        }));
    }
}
