//! One share's revision database: `<state>/share/<name>.db`.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use phux_protocol::share::{ShareAnswer, ShareCode};

pub(super) fn open(path: &Path) -> Result<Connection, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let conn = Connection::open(path).map_err(|error| error.to_string())?;
    // Writers and the change feed share this file. WAL lets a poll read
    // while a publish commits, and the busy timeout waits out that lock.
    let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
    let _ = conn.query_row("PRAGMA journal_mode=WAL", [], |row| row.get::<_, String>(0));
    // Old stages had no owner or upload ID and cannot safely be resumed.
    // The old receipts likewise have no actor/path, so don't read them back.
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
         CREATE TABLE IF NOT EXISTS write_receipts (
           actor TEXT NOT NULL,
           path TEXT NOT NULL,
           key TEXT NOT NULL,
           answer TEXT NOT NULL,
           PRIMARY KEY (actor, path, key)
         );
         CREATE TABLE IF NOT EXISTS staged_uploads (
           actor TEXT NOT NULL,
           path TEXT NOT NULL,
           id TEXT NOT NULL,
           bytes BLOB NOT NULL,
           if_absent INTEGER NOT NULL,
           PRIMARY KEY (actor, path, id)
         );
         DROP TABLE IF EXISTS staging;",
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

pub(super) struct FileStamp<'a> {
    pub path: &'a str,
    pub rev: u64,
    pub sha256: &'a str,
    pub size: u64,
    pub mtime: i64,
    pub mtime_ns: i64,
    pub ctime_ns: i64,
    pub ino: u64,
}

pub(super) fn upsert_file(conn: &Connection, file: &FileStamp<'_>) -> Result<(), String> {
    conn.execute(
        "INSERT INTO files (path, rev, sha256, size, mtime, mtime_ns, ctime_ns, ino)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(path) DO UPDATE SET
           rev = excluded.rev, sha256 = excluded.sha256, size = excluded.size,
           mtime = excluded.mtime, mtime_ns = excluded.mtime_ns,
           ctime_ns = excluded.ctime_ns, ino = excluded.ino",
        params![
            file.path,
            i64::try_from(file.rev).unwrap_or(i64::MAX),
            file.sha256,
            i64::try_from(file.size).unwrap_or(i64::MAX),
            file.mtime,
            file.mtime_ns,
            file.ctime_ns,
            i64::try_from(file.ino).unwrap_or(i64::MAX)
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

pub(super) fn idempotent(
    conn: &Connection,
    actor: &str,
    path: &str,
    key: &str,
) -> Result<Option<ShareAnswer>, String> {
    let text: Option<String> = conn
        .query_row(
            "SELECT answer FROM write_receipts WHERE actor = ?1 AND path = ?2 AND key = ?3",
            params![actor, path, key],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    text.map_or(Ok(None), |text| {
        serde_json::from_str(&text)
            .map(Some)
            .map_err(|error| error.to_string())
    })
}

pub(super) fn remember(
    conn: &Connection,
    actor: &str,
    path: &str,
    key: &str,
    answer: &ShareAnswer,
) -> Result<(), String> {
    let text = serde_json::to_string(answer).map_err(|error| error.to_string())?;
    conn.execute(
        "INSERT INTO write_receipts (actor, path, key, answer) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(actor, path, key) DO NOTHING",
        params![actor, path, key, text],
    )
    .map(|_rows| ())
    .map_err(|error| error.to_string())
}

/// Share identity is implicit in the database; all other dimensions are
/// needed to find one upload, even on a freshly opened connection.
pub(super) struct Upload<'a> {
    pub actor: &'a str,
    pub path: &'a str,
    pub id: &'a str,
}

impl Upload<'_> {
    pub(super) fn staged(&self, conn: &Connection) -> Result<Option<(Vec<u8>, bool)>, String> {
        conn.query_row(
            "SELECT bytes, if_absent FROM staged_uploads
             WHERE actor = ?1 AND path = ?2 AND id = ?3",
            params![self.actor, self.path, self.id],
            |row| Ok((row.get(0)?, row.get::<_, i64>(1)? != 0)),
        )
        .optional()
        .map_err(|error| error.to_string())
    }

    pub(super) fn save(
        &self,
        conn: &Connection,
        bytes: &[u8],
        if_absent: bool,
    ) -> Result<(), String> {
        conn.execute(
            "INSERT INTO staged_uploads (actor, path, id, bytes, if_absent)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(actor, path, id) DO UPDATE SET bytes = excluded.bytes,
                                                       if_absent = excluded.if_absent",
            params![self.actor, self.path, self.id, bytes, i64::from(if_absent)],
        )
        .map(|_rows| ())
        .map_err(|error| error.to_string())
    }

    pub(super) fn clear(&self, conn: &Connection) -> Result<(), String> {
        conn.execute(
            "DELETE FROM staged_uploads WHERE actor = ?1 AND path = ?2 AND id = ?3",
            params![self.actor, self.path, self.id],
        )
        .map(|_rows| ())
        .map_err(|error| error.to_string())
    }
}

pub(super) const fn error(code: ShareCode) -> ShareAnswer {
    ShareAnswer::Error { code, detail: None }
}

pub(super) fn bytes_used(conn: &Connection) -> Result<u64, String> {
    let files = one_u64(conn, "SELECT COALESCE(SUM(size), 0) FROM files", &[])?;
    let staged = one_u64(
        conn,
        "SELECT COALESCE(SUM(LENGTH(bytes)), 0) FROM staged_uploads",
        &[],
    )?;
    Ok(files.saturating_add(staged))
}

pub(super) fn file_size(conn: &Connection, path: &str) -> Result<u64, String> {
    let value: Option<i64> = conn
        .query_row("SELECT size FROM files WHERE path = ?1", [path], |row| {
            row.get(0)
        })
        .optional()
        .map_err(|error| error.to_string())?;
    Ok(u64::try_from(value.unwrap_or(0).max(0)).unwrap_or(0))
}

fn one_u64(
    conn: &Connection,
    sql: &str,
    params: &[&dyn rusqlite::types::ToSql],
) -> Result<u64, String> {
    let value: i64 = conn
        .query_row(sql, params, |row| row.get(0))
        .map_err(|error| error.to_string())?;
    u64::try_from(value.max(0)).map_err(|error| error.to_string())
}

pub(super) fn refusal(code: ShareCode, detail: impl Into<String>) -> ShareAnswer {
    ShareAnswer::Error {
        code,
        detail: Some(detail.into()),
    }
}
