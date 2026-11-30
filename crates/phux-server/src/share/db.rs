//! One share's revision database: `<state>/share/<name>.db`.
//!
//! Opened once, with the share. A command does not run DDL.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use phux_protocol::share::{ShareAnswer, ShareCode};

/// A publish this server performed.
pub(super) const ORIGIN_WRITE: &str = "write";
/// A change noticed by comparing size, mtime, and inode.
pub(super) const ORIGIN_EXTERNAL: &str = "external";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS meta (seq INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS files (
  path TEXT PRIMARY KEY,
  rev INTEGER NOT NULL,
  sha256 TEXT NOT NULL,
  size INTEGER NOT NULL,
  mtime INTEGER NOT NULL,
  mtime_nsec INTEGER NOT NULL DEFAULT 0,
  ino INTEGER NOT NULL,
  origin TEXT NOT NULL DEFAULT 'write'
);
CREATE TABLE IF NOT EXISTS idem (
  credential TEXT NOT NULL,
  share TEXT NOT NULL,
  key TEXT NOT NULL,
  request_hash TEXT NOT NULL,
  answer TEXT NOT NULL,
  PRIMARY KEY (credential, share, key)
);
";

pub(super) fn open(path: &Path) -> Result<Connection, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let conn = Connection::open(path).map_err(|error| error.to_string())?;
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|error| error.to_string())?;
    migrate(&conn)?;
    conn.execute_batch(SCHEMA)
        .map_err(|error| error.to_string())?;
    conn.execute_batch("INSERT INTO meta (seq) SELECT 0 WHERE NOT EXISTS (SELECT 1 FROM meta);")
        .map_err(|error| error.to_string())?;
    Ok(conn)
}

fn migrate(conn: &Connection) -> Result<(), String> {
    if has_column(conn, "idem", "key")? && !has_column(conn, "idem", "request_hash")? {
        conn.execute("DROP TABLE idem", [])
            .map_err(|error| error.to_string())?;
    }
    if table_exists(conn, "staging")? {
        conn.execute("DROP TABLE staging", [])
            .map_err(|error| error.to_string())?;
    }
    if table_exists(conn, "files")? && !has_column(conn, "files", "mtime_nsec")? {
        conn.execute(
            "ALTER TABLE files ADD COLUMN mtime_nsec INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .map_err(|error| error.to_string())?;
    }
    if table_exists(conn, "files")? && !has_column(conn, "files", "origin")? {
        conn.execute(
            "ALTER TABLE files ADD COLUMN origin TEXT NOT NULL DEFAULT 'write'",
            [],
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn table_exists(conn: &Connection, table: &str) -> Result<bool, String> {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [table],
        |_| Ok(()),
    )
    .optional()
    .map(|row| row.is_some())
    .map_err(|error| error.to_string())
}

fn has_column(conn: &Connection, table: &str, column: &str) -> Result<bool, String> {
    if !table_exists(conn, table)? {
        return Ok(false);
    }
    let sql = match table {
        "files" => "PRAGMA table_info(files)",
        "idem" => "PRAGMA table_info(idem)",
        _ => return Ok(false),
    };
    let mut stmt = conn.prepare(sql).map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|error| error.to_string())?;
    for name in rows {
        if name.map_err(|error| error.to_string())? == column {
            return Ok(true);
        }
    }
    Ok(false)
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
    pub sha256: String,
    pub size: u64,
    pub mtime: i64,
    pub mtime_nsec: i64,
    pub ino: u64,
}

pub(super) fn file(conn: &Connection, path: &str) -> Result<Option<Row>, String> {
    conn.query_row(
        "SELECT rev, sha256, size, mtime, mtime_nsec, ino FROM files WHERE path = ?1",
        [path],
        |row| {
            Ok(Row {
                rev: u64::try_from(row.get::<_, i64>(0)?).unwrap_or(0),
                sha256: row.get(1)?,
                size: u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
                mtime: row.get(3)?,
                mtime_nsec: row.get(4)?,
                ino: u64::try_from(row.get::<_, i64>(5)?).unwrap_or(0),
            })
        },
    )
    .optional()
    .map_err(|error| error.to_string())
}

pub(super) struct Saved<'a> {
    pub path: &'a str,
    pub rev: u64,
    pub sha256: &'a str,
    pub size: u64,
    pub mtime: i64,
    pub mtime_nsec: i64,
    pub ino: u64,
    pub origin: &'a str,
}

pub(super) fn upsert_file(conn: &Connection, file: &Saved<'_>) -> Result<(), String> {
    conn.execute(
        "INSERT INTO files (path, rev, sha256, size, mtime, mtime_nsec, ino, origin)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(path) DO UPDATE SET
           rev = excluded.rev, sha256 = excluded.sha256, size = excluded.size,
           mtime = excluded.mtime, mtime_nsec = excluded.mtime_nsec,
           ino = excluded.ino, origin = excluded.origin",
        params![
            file.path,
            i64::try_from(file.rev).unwrap_or(i64::MAX),
            file.sha256,
            i64::try_from(file.size).unwrap_or(i64::MAX),
            file.mtime,
            file.mtime_nsec,
            i64::try_from(file.ino).unwrap_or(i64::MAX),
            file.origin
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

/// One idempotency row to write in the same transaction as the change.
pub(super) struct IdemWrite<'a> {
    pub credential: &'a str,
    pub share: &'a str,
    pub key: &'a str,
    pub hash: &'a str,
}

/// Run `change`, bump the sequence, and optionally store an idempotency
/// row, in one transaction. `answer` sees the sequence from that bump.
pub(super) fn commit_answer(
    conn: &mut Connection,
    change: impl FnOnce(&Connection) -> Result<(), String>,
    answer: impl FnOnce(u64) -> ShareAnswer,
    idem: Option<IdemWrite<'_>>,
) -> Result<ShareAnswer, String> {
    let tx = conn.transaction().map_err(|error| error.to_string())?;
    change(&tx)?;
    let seq = bump(&tx)?;
    let answer = answer(seq);
    if let Some(idem) = idem {
        remember(
            &tx,
            idem.credential,
            idem.share,
            idem.key,
            idem.hash,
            &answer,
        )?;
    }
    tx.commit().map_err(|error| error.to_string())?;
    Ok(answer)
}

pub(super) struct IdemHit {
    pub hash: String,
    pub answer: ShareAnswer,
}

pub(super) fn idempotent(
    conn: &Connection,
    credential: &str,
    share: &str,
    key: &str,
) -> Result<Option<IdemHit>, String> {
    conn.query_row(
        "SELECT request_hash, answer FROM idem
         WHERE credential = ?1 AND share = ?2 AND key = ?3",
        [credential, share, key],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
    )
    .optional()
    .map_err(|error| error.to_string())?
    .map_or(Ok(None), |(hash, text)| {
        let answer = serde_json::from_str(&text).map_err(|error| error.to_string())?;
        Ok(Some(IdemHit { hash, answer }))
    })
}

pub(super) fn remember(
    conn: &Connection,
    credential: &str,
    share: &str,
    key: &str,
    hash: &str,
    answer: &ShareAnswer,
) -> Result<(), String> {
    let text = serde_json::to_string(answer).map_err(|error| error.to_string())?;
    conn.execute(
        "INSERT INTO idem (credential, share, key, request_hash, answer)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![credential, share, key, hash, text],
    )
    .map(|_rows| ())
    .map_err(|error| error.to_string())
}

pub(super) const fn error(code: ShareCode) -> ShareAnswer {
    ShareAnswer::Error {
        code,
        current_rev: None,
        current_sha: None,
    }
}

pub(super) fn stale(rev: u64, sha: impl Into<String>) -> ShareAnswer {
    ShareAnswer::Error {
        code: ShareCode::StaleRevision,
        current_rev: Some(rev),
        current_sha: Some(sha.into()),
    }
}
