//! Schema version 1: `PRAGMA user_version` is 1 after a successful open.
//!
//! `WAL` with `synchronous=FULL` makes each commit durable before it returns.
//! A newer `user_version` is refused with [`Error::UnsupportedSchema`]; a
//! damaged file is reported as [`Error::Corrupt`] and never rebuilt.
//!
//! Object state lives only in the ordered `event` log; `authority` holds the
//! lineage and activation fence, and `operation` holds admitted operations.

use std::time::Duration;

use rusqlite::{Connection, ErrorCode};

use crate::error::Error;

/// The newest `user_version` this binary reads or writes.
pub(crate) const USER_VERSION: i64 = 1;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS authority (
    singleton INTEGER NOT NULL PRIMARY KEY CHECK (singleton = 1),
    coordinator_id BLOB NOT NULL CHECK (length(coordinator_id) = 16),
    authority_epoch INTEGER,
    activation_sequence INTEGER,
    fencing_token_sha256 BLOB,
    incarnation_id BLOB,
    activated_at INTEGER,
    expires_at INTEGER,
    CHECK (
        (authority_epoch IS NULL AND activation_sequence IS NULL
         AND fencing_token_sha256 IS NULL AND incarnation_id IS NULL
         AND activated_at IS NULL AND expires_at IS NULL)
        OR
        (authority_epoch >= 1 AND activation_sequence >= 1
         AND length(fencing_token_sha256) = 32 AND length(incarnation_id) = 16
         AND activated_at IS NOT NULL AND expires_at > activated_at)
    )
);
CREATE TABLE IF NOT EXISTS operation (
    coordinator_id BLOB NOT NULL CHECK (length(coordinator_id) = 16),
    id BLOB NOT NULL CHECK (length(id) = 16),
    kind INTEGER NOT NULL,
    principal BLOB NOT NULL CHECK (length(principal) = 32),
    digest BLOB NOT NULL CHECK (length(digest) = 32),
    state INTEGER NOT NULL CHECK (state IN (0, 1, 2, 3, 4)),
    admitted_epoch INTEGER NOT NULL CHECK (admitted_epoch >= 1),
    admitted_sequence INTEGER NOT NULL CHECK (admitted_sequence >= 0),
    completed_sequence INTEGER NOT NULL CHECK (completed_sequence >= admitted_sequence),
    result_json TEXT,
    created_object_kind INTEGER,
    created_object_id BLOB,
    final_state INTEGER,
    created_at INTEGER NOT NULL,
    completed_at INTEGER,
    PRIMARY KEY (coordinator_id, id)
);
CREATE TABLE IF NOT EXISTS event (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    event_id BLOB NOT NULL UNIQUE CHECK (length(event_id) = 16),
    ts INTEGER NOT NULL,
    principal BLOB NOT NULL CHECK (length(principal) = 32),
    operation_id BLOB NOT NULL CHECK (length(operation_id) = 16),
    kind INTEGER NOT NULL,
    object_kind INTEGER NOT NULL,
    object_id BLOB NOT NULL CHECK (length(object_id) = 16),
    revision INTEGER NOT NULL CHECK (revision >= 1),
    schema INTEGER NOT NULL CHECK (schema = 1),
    payload TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS event_operation ON event (operation_id);
";

/// Apply durability pragmas and migrate a fresh file to [`USER_VERSION`].
///
/// A file whose `user_version` is newer than `supported` is refused before
/// integrity work; a damaged file is [`Error::Corrupt`].
pub(crate) fn prepare_supported(conn: &Connection, supported: i64) -> Result<(), Error> {
    conn.pragma_update(None, "foreign_keys", "ON")
        .map_err(classify)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    let mode: String = conn
        .pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))
        .map_err(classify)?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(Error::Storage(format!("journal_mode is {mode}")));
    }
    conn.pragma_update(None, "synchronous", "FULL")
        .map_err(classify)?;
    let version = user_version(conn)?;
    match version {
        0 => {
            ensure_empty(conn)?;
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(SCHEMA).map_err(classify)?;
            tx.pragma_update(None, "user_version", supported)?;
            tx.commit().map_err(classify)?;
        }
        found if found == supported => {}
        found => {
            return Err(Error::UnsupportedSchema { found, supported });
        }
    }
    check_integrity(conn)
}

pub(crate) fn user_version(conn: &Connection) -> Result<i64, Error> {
    conn.pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(classify)
}

/// A `user_version` 0 file must be empty; tables without a version are not a
/// coordinator store.
fn ensure_empty(conn: &Connection) -> Result<(), Error> {
    let tables: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name NOT LIKE 'sqlite_%'",
            [],
            |row| row.get(0),
        )
        .map_err(classify)?;
    if tables != 0 {
        return Err(Error::Corrupt(format!(
            "user_version is 0 but the file has {tables} tables"
        )));
    }
    Ok(())
}

fn check_integrity(conn: &Connection) -> Result<(), Error> {
    let mut statement = conn.prepare("PRAGMA quick_check").map_err(classify)?;
    let rows = statement
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(classify)?;
    let mut findings = Vec::new();
    for row in rows {
        findings.push(row.map_err(classify)?);
    }
    if findings == ["ok"] {
        Ok(())
    } else {
        Err(Error::Corrupt(findings.join("; ")))
    }
}

/// Map `SQLite` corruption and not-a-database failures to [`Error::Corrupt`].
pub(crate) fn classify(err: rusqlite::Error) -> Error {
    if is_corruption(&err) {
        Error::Corrupt(err.to_string())
    } else {
        Error::Sqlite(err)
    }
}

/// Apply [`classify`] to a store error from a `SQLite` read.
pub(crate) fn classify_error(err: Error) -> Error {
    match err {
        Error::Sqlite(sqlite) => classify(sqlite),
        other => other,
    }
}

const fn is_corruption(err: &rusqlite::Error) -> bool {
    match err {
        rusqlite::Error::SqliteFailure(failure, _) => matches!(
            failure.code,
            ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase
        ),
        _ => false,
    }
}

/// Convert a non-negative counter to the signed integer `SQLite` stores.
pub(crate) fn sql_int(value: u64) -> Result<i64, Error> {
    i64::try_from(value).map_err(|_| Error::Corrupt("integer exceeds i64".to_owned()))
}

/// Read a non-negative integer `SQLite` stored.
pub(crate) fn sql_u64(value: i64) -> Result<u64, Error> {
    u64::try_from(value).map_err(|_| Error::Corrupt("negative integer stored".to_owned()))
}
