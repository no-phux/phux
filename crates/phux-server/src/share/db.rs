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
           created INTEGER NOT NULL DEFAULT 0,
           PRIMARY KEY (actor, path, id)
         );
         CREATE TABLE IF NOT EXISTS trash (
           seq INTEGER PRIMARY KEY,
           path TEXT NOT NULL,
           name TEXT NOT NULL,
           rev INTEGER NOT NULL,
           sha256 TEXT NOT NULL,
           size INTEGER NOT NULL,
           expires INTEGER NOT NULL
         );
         DROP TABLE IF EXISTS staging;",
    )
    .map_err(|error| error.to_string())?;
    ensure_stage_created(&conn)?;
    prune_stages(&conn, now_secs())?;
    Ok(conn)
}

/// A staged upload older than this is abandoned. Same hour as trash.
pub(super) const STAGE_TTL_SECS: i64 = 3600;

/// Live staged uploads one actor may hold at once.
pub(super) const MAX_LIVE_STAGES_PER_ACTOR: i64 = 8;

fn ensure_stage_created(conn: &Connection) -> Result<(), String> {
    let mut info = conn
        .prepare("PRAGMA table_info(staged_uploads)")
        .map_err(|error| error.to_string())?;
    let names = info
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    if names.iter().any(|name| name == "created") {
        return Ok(());
    }
    conn.execute(
        "ALTER TABLE staged_uploads ADD COLUMN created INTEGER NOT NULL DEFAULT 0",
        [],
    )
    .map(|_rows| ())
    .map_err(|error| error.to_string())
}

/// Drop staged uploads whose `created` is at least [`STAGE_TTL_SECS`] ago.
pub(super) fn prune_stages(conn: &Connection, now: i64) -> Result<(), String> {
    conn.execute(
        "DELETE FROM staged_uploads WHERE created <= ?1",
        [now.saturating_sub(STAGE_TTL_SECS)],
    )
    .map(|_rows| ())
    .map_err(|error| error.to_string())
}

fn now_secs() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs()),
    )
    .unwrap_or(i64::MAX)
}

fn stage_count(conn: &Connection, actor: &str) -> Result<i64, String> {
    conn.query_row(
        "SELECT COUNT(*) FROM staged_uploads WHERE actor = ?1",
        [actor],
        |row| row.get(0),
    )
    .map_err(|error| error.to_string())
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

    pub(super) fn staged_len(&self, conn: &Connection) -> Result<u64, String> {
        Ok(self
            .staged(conn)?
            .map_or(0, |(bytes, _)| bytes.len() as u64))
    }

    pub(super) fn save(
        &self,
        conn: &Connection,
        bytes: &[u8],
        if_absent: bool,
    ) -> Result<(), String> {
        let now = now_secs();
        prune_stages(conn, now)?;
        let continuing = self.staged(conn)?.is_some();
        if !continuing && stage_count(conn, self.actor)? >= MAX_LIVE_STAGES_PER_ACTOR {
            return Err("too many staged uploads".to_owned());
        }
        conn.execute(
            "INSERT INTO staged_uploads (actor, path, id, bytes, if_absent, created)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(actor, path, id) DO UPDATE SET bytes = excluded.bytes,
                                                       if_absent = excluded.if_absent",
            params![
                self.actor,
                self.path,
                self.id,
                bytes,
                i64::from(if_absent),
                now
            ],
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
    let trash = one_u64(conn, "SELECT COALESCE(SUM(size), 0) FROM trash", &[])?;
    Ok(files.saturating_add(staged).saturating_add(trash))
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

thread_local! {
    static FAIL_PUBLISH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FAIL_REMOVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Fail the next publish transaction before it commits.
#[cfg(test)]
pub(super) fn fail_publish(on: bool) {
    FAIL_PUBLISH.set(on);
}

/// Fail the next removal transaction before it commits.
#[cfg(test)]
pub(super) fn fail_remove(on: bool) {
    FAIL_REMOVE.set(on);
}

pub(super) fn publish_should_fail() -> bool {
    FAIL_PUBLISH.get()
}

pub(super) fn remove_should_fail() -> bool {
    FAIL_REMOVE.get()
}

pub(super) fn next_seq(conn: &Connection) -> Result<u64, String> {
    Ok(seq(conn)?.saturating_add(1))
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

pub(super) fn insert_trash(conn: &Connection, trash: &TrashInsert) -> Result<(), String> {
    conn.execute(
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
    .map(|_rows| ())
    .map_err(|error| error.to_string())
}

pub(super) struct Tracked {
    pub rev: u64,
    pub sha256: String,
}

pub(super) fn tracked(conn: &Connection, path: &str) -> Result<Option<Tracked>, String> {
    conn.query_row(
        "SELECT rev, sha256 FROM files WHERE path = ?1",
        [path],
        |row| {
            Ok(Tracked {
                rev: u64::try_from(row.get::<_, i64>(0)?).unwrap_or(0),
                sha256: row.get(1)?,
            })
        },
    )
    .optional()
    .map_err(|error| error.to_string())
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
