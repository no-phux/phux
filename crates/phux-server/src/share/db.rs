//! One share's revision database: `<state>/share/<name>.db`.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
#[cfg(test)]
use std::cell::Cell;

use phux_protocol::share::{ShareAnswer, ShareCode};

pub(super) fn open(path: &Path) -> Result<Connection, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let conn = Connection::open(path).map_err(|error| error.to_string())?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS meta (seq INTEGER NOT NULL);
         INSERT INTO meta (seq) SELECT 0 WHERE NOT EXISTS (SELECT 1 FROM meta);
         CREATE TABLE IF NOT EXISTS files (
           path TEXT PRIMARY KEY,
           rev INTEGER NOT NULL,
           sha256 TEXT NOT NULL,
           size INTEGER NOT NULL,
           mtime INTEGER NOT NULL,
           ino INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS idem (
           key TEXT PRIMARY KEY,
           answer TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS staging (
           path TEXT PRIMARY KEY,
           bytes BLOB NOT NULL,
           if_absent INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS trash (
           seq INTEGER PRIMARY KEY,
           path TEXT NOT NULL,
           name TEXT NOT NULL,
           rev INTEGER NOT NULL,
           sha256 TEXT NOT NULL,
           size INTEGER NOT NULL,
           expires INTEGER NOT NULL
         );",
    )
    .map_err(|error| error.to_string())?;
    Ok(conn)
}

pub(super) fn seq(conn: &Connection) -> Result<u64, String> {
    let value: i64 = conn
        .query_row("SELECT seq FROM meta", [], |row| row.get(0))
        .map_err(|error| error.to_string())?;
    u64::try_from(value).map_err(|error| error.to_string())
}

pub(super) fn bump(conn: &Connection) -> Result<u64, String> {
    conn.execute("UPDATE meta SET seq = seq + 1", [])
        .map_err(|error| error.to_string())?;
    seq(conn)
}

pub(super) struct Row {
    pub rev: u64,
}

pub(super) fn file(conn: &Connection, path: &str) -> Result<Option<Row>, String> {
    conn.query_row("SELECT rev FROM files WHERE path = ?1", [path], |row| {
        let rev: i64 = row.get(0)?;
        Ok(Row {
            rev: u64::try_from(rev).unwrap_or(0),
        })
    })
    .optional()
    .map_err(|error| error.to_string())
}

pub(super) fn upsert_file(
    conn: &Connection,
    path: &str,
    rev: u64,
    sha256: &str,
    size: u64,
    mtime: i64,
    ino: u64,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO files (path, rev, sha256, size, mtime, ino)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(path) DO UPDATE SET
           rev = excluded.rev, sha256 = excluded.sha256, size = excluded.size,
           mtime = excluded.mtime, ino = excluded.ino",
        params![
            path,
            i64::try_from(rev).unwrap_or(i64::MAX),
            sha256,
            i64::try_from(size).unwrap_or(i64::MAX),
            mtime,
            i64::try_from(ino).unwrap_or(i64::MAX)
        ],
    )
    .map(|_rows| ())
    .map_err(|error| error.to_string())
}

pub(super) fn delete_file(conn: &Connection, path: &str) -> Result<(), String> {
    conn.execute("DELETE FROM files WHERE path = ?1", [path])
        .map(|_rows| ())
        .map_err(|error| error.to_string())
}

pub(super) fn idempotent(conn: &Connection, key: &str) -> Result<Option<ShareAnswer>, String> {
    let text: Option<String> = conn
        .query_row("SELECT answer FROM idem WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .optional()
        .map_err(|error| error.to_string())?;
    text.map_or(Ok(None), |text| {
        serde_json::from_str(&text)
            .map(Some)
            .map_err(|error| error.to_string())
    })
}

pub(super) fn remember(conn: &Connection, key: &str, answer: &ShareAnswer) -> Result<(), String> {
    let text = serde_json::to_string(answer).map_err(|error| error.to_string())?;
    conn.execute(
        "INSERT INTO idem (key, answer) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET answer = excluded.answer",
        params![key, text],
    )
    .map(|_rows| ())
    .map_err(|error| error.to_string())
}

pub(super) fn staged(conn: &Connection, path: &str) -> Result<Option<(Vec<u8>, bool)>, String> {
    conn.query_row(
        "SELECT bytes, if_absent FROM staging WHERE path = ?1",
        [path],
        |row| Ok((row.get(0)?, row.get::<_, i64>(1)? != 0)),
    )
    .optional()
    .map_err(|error| error.to_string())
}

pub(super) fn save_staged(
    conn: &Connection,
    path: &str,
    bytes: &[u8],
    if_absent: bool,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO staging (path, bytes, if_absent) VALUES (?1, ?2, ?3)
         ON CONFLICT(path) DO UPDATE SET bytes = excluded.bytes, if_absent = excluded.if_absent",
        params![path, bytes, i64::from(if_absent)],
    )
    .map(|_rows| ())
    .map_err(|error| error.to_string())
}

pub(super) fn clear_staged(conn: &Connection, path: &str) -> Result<(), String> {
    conn.execute("DELETE FROM staging WHERE path = ?1", [path])
        .map(|_rows| ())
        .map_err(|error| error.to_string())
}

pub(super) const fn error(code: ShareCode) -> ShareAnswer {
    ShareAnswer::Error { code, detail: None }
}

pub(super) fn refusal(code: ShareCode, detail: impl Into<String>) -> ShareAnswer {
    ShareAnswer::Error {
        code,
        detail: Some(detail.into()),
    }
}

#[cfg(test)]
thread_local! {
    static FAIL_PUBLISH: Cell<bool> = const { Cell::new(false) };
    static FAIL_REMOVE: Cell<bool> = const { Cell::new(false) };
}

/// Fail the next publish transaction before it commits. The upsert and
/// the sequence bump roll back together.
#[cfg(test)]
pub(super) fn fail_publish(on: bool) {
    FAIL_PUBLISH.set(on);
}

/// Fail the next removal transaction before it commits.
#[cfg(test)]
pub(super) fn fail_remove(on: bool) {
    FAIL_REMOVE.set(on);
}

pub(super) fn next_seq(conn: &Connection) -> Result<u64, String> {
    Ok(seq(conn)?.saturating_add(1))
}

pub(super) fn commit_publish(
    conn: &Connection,
    path: &str,
    rev: u64,
    sha256: &str,
    size: u64,
    mtime: i64,
    ino: u64,
) -> Result<u64, String> {
    let tx = conn
        .unchecked_transaction()
        .map_err(|error| error.to_string())?;
    upsert_file(&tx, path, rev, sha256, size, mtime, ino)?;
    clear_staged(&tx, path)?;
    #[cfg(test)]
    if FAIL_PUBLISH.get() {
        return Err("publish commit failed".to_owned());
    }
    let seq = bump(&tx)?;
    tx.commit().map_err(|error| error.to_string())?;
    Ok(seq)
}

pub(super) struct TrashInsert {
    pub seq: u64,
    pub path: String,
    pub name: String,
    pub rev: u64,
    pub sha256: String,
    pub size: u64,
    pub expires: i64,
}

pub(super) fn commit_remove(
    conn: &Connection,
    path: &str,
    trash: &TrashInsert,
) -> Result<u64, String> {
    let tx = conn
        .unchecked_transaction()
        .map_err(|error| error.to_string())?;
    delete_file(&tx, path)?;
    clear_staged(&tx, path)?;
    let seq = bump(&tx)?;
    if seq != trash.seq {
        return Err("share sequence moved".to_owned());
    }
    tx.execute(
        "INSERT INTO trash (seq, path, name, rev, sha256, size, expires)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            i64::try_from(trash.seq).unwrap_or(i64::MAX),
            trash.path,
            trash.name,
            i64::try_from(trash.rev).unwrap_or(0),
            trash.sha256,
            i64::try_from(trash.size).unwrap_or(0),
            trash.expires,
        ],
    )
    .map_err(|error| error.to_string())?;
    #[cfg(test)]
    if FAIL_REMOVE.get() {
        return Err("remove commit failed".to_owned());
    }
    tx.commit().map_err(|error| error.to_string())?;
    Ok(seq)
}

pub(super) struct RestoreCommit<'a> {
    pub path: &'a str,
    pub rev: u64,
    pub sha256: &'a str,
    pub size: u64,
    pub mtime: i64,
    pub ino: u64,
    pub trash_seq: u64,
}

pub(super) fn commit_restore(conn: &Connection, row: &RestoreCommit<'_>) -> Result<u64, String> {
    let tx = conn
        .unchecked_transaction()
        .map_err(|error| error.to_string())?;
    upsert_file(
        &tx, row.path, row.rev, row.sha256, row.size, row.mtime, row.ino,
    )?;
    tx.execute(
        "DELETE FROM trash WHERE seq = ?1",
        [i64::try_from(row.trash_seq).unwrap_or(i64::MAX)],
    )
    .map_err(|error| error.to_string())?;
    let seq = bump(&tx)?;
    tx.commit().map_err(|error| error.to_string())?;
    Ok(seq)
}

pub(super) struct Tracked {
    pub rev: u64,
    pub sha256: String,
    pub size: u64,
}

pub(super) fn tracked(conn: &Connection, path: &str) -> Result<Option<Tracked>, String> {
    conn.query_row(
        "SELECT rev, sha256, size FROM files WHERE path = ?1",
        [path],
        |row| {
            Ok(Tracked {
                rev: u64::try_from(row.get::<_, i64>(0)?).unwrap_or(0),
                sha256: row.get(1)?,
                size: u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
            })
        },
    )
    .optional()
    .map_err(|error| error.to_string())
}

pub(super) fn file_bytes(conn: &Connection, path: &str) -> Result<u64, String> {
    Ok(tracked(conn, path)?.map_or(0, |row| row.size))
}

fn sum_column(conn: &Connection, sql: &str) -> Result<u64, String> {
    let value: i64 = conn
        .query_row(sql, [], |row| row.get(0))
        .map_err(|error| error.to_string())?;
    u64::try_from(value.max(0)).map_err(|error| error.to_string())
}

pub(super) fn bytes_used(conn: &Connection) -> Result<u64, String> {
    let files = sum_column(conn, "SELECT COALESCE(SUM(size), 0) FROM files")?;
    let trash = sum_column(conn, "SELECT COALESCE(SUM(size), 0) FROM trash")?;
    Ok(files.saturating_add(trash))
}

pub(super) struct TrashRow {
    pub seq: u64,
    pub name: String,
    pub rev: u64,
    pub sha256: String,
    pub size: u64,
}

pub(super) fn latest_trash(
    conn: &Connection,
    path: &str,
    now: i64,
) -> Result<Option<TrashRow>, String> {
    conn.query_row(
        "SELECT seq, name, rev, sha256, size FROM trash
         WHERE path = ?1 AND expires > ?2
         ORDER BY seq DESC LIMIT 1",
        params![path, now],
        |row| {
            Ok(TrashRow {
                seq: u64::try_from(row.get::<_, i64>(0)?).unwrap_or(0),
                name: row.get(1)?,
                rev: u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
                sha256: row.get(3)?,
                size: u64::try_from(row.get::<_, i64>(4)?).unwrap_or(0),
            })
        },
    )
    .optional()
    .map_err(|error| error.to_string())
}

pub(super) fn expired_trash(conn: &Connection, now: i64) -> Result<Vec<(u64, String)>, String> {
    let mut stmt = conn
        .prepare("SELECT seq, name FROM trash WHERE expires <= ?1")
        .map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map([now], |row| {
            Ok((
                u64::try_from(row.get::<_, i64>(0)?).unwrap_or(0),
                row.get(1)?,
            ))
        })
        .map_err(|error| error.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())
}

pub(super) fn delete_trash(conn: &Connection, seq: u64) -> Result<(), String> {
    conn.execute(
        "DELETE FROM trash WHERE seq = ?1",
        [i64::try_from(seq).unwrap_or(i64::MAX)],
    )
    .map(|_rows| ())
    .map_err(|error| error.to_string())
}
