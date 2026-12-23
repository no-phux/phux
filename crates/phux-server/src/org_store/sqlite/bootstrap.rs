//! Open and migrate the organization database before an owner loads records.

use std::path::Path;

use phux_work::snapshot::{snapshot, snapshot_dir};
use rusqlite::{Connection, TransactionBehavior};

use super::{StoreError, check_writer};

/// The schema version this binary writes.
pub const SCHEMA_VERSION: i64 = 1;

/// Schema migrations, in order. `PRAGMA user_version` is the index of the
/// last one applied.
const MIGRATIONS: &[&str] = &[r"
CREATE TABLE meta (
    k TEXT PRIMARY KEY,
    v BLOB NOT NULL
);
CREATE TABLE sessions (
    key BLOB PRIMARY KEY,
    name TEXT NOT NULL,
    lifetime TEXT NOT NULL,
    awaiting INTEGER NOT NULL,
    revision INTEGER NOT NULL,
    record TEXT NOT NULL
);
CREATE INDEX sessions_awaiting ON sessions(awaiting) WHERE awaiting = 1;
CREATE TABLE resources (
    key BLOB PRIMARY KEY,
    session BLOB NOT NULL,
    kind TEXT NOT NULL,
    exec_state TEXT,
    revision INTEGER NOT NULL,
    record TEXT NOT NULL
);
CREATE INDEX resources_session ON resources(session);
CREATE INDEX resources_exec_state ON resources(exec_state);
CREATE TABLE arrangements (
    key BLOB PRIMARY KEY,
    owner BLOB NOT NULL,
    revision INTEGER NOT NULL,
    record TEXT NOT NULL
);
CREATE INDEX arrangements_owner ON arrangements(owner);
CREATE TABLE receipts (
    operation BLOB PRIMARY KEY,
    at INTEGER NOT NULL,
    receipt TEXT NOT NULL
);
CREATE INDEX receipts_at ON receipts(at);
CREATE TABLE tombstones (
    key BLOB PRIMARY KEY,
    removed_at INTEGER NOT NULL
);
CREATE INDEX tombstones_removed_at ON tombstones(removed_at);
CREATE TABLE migrations (
    name TEXT PRIMARY KEY,
    at INTEGER NOT NULL
);
"];

pub(super) fn open(path: &Path) -> Result<Connection, StoreError> {
    open_with(path, MIGRATIONS)
}

/// [`open`] for a binary whose schema is the last of `migrations`.
fn open_with(path: &Path, migrations: &[&str]) -> Result<Connection, StoreError> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "FULL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    migrate(&mut conn, path, migrations)?;
    Ok(conn)
}

fn migrate(conn: &mut Connection, path: &Path, migrations: &[&str]) -> Result<(), StoreError> {
    let supported = i64::try_from(migrations.len()).unwrap_or(i64::MAX);
    let data_version: i64 = conn.pragma_query_value(None, "data_version", |row| row.get(0))?;
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version > supported {
        return Err(StoreError::UnsupportedVersion {
            found: version,
            supported,
        });
    }
    if version == supported {
        return Ok(());
    }
    if version > 0 {
        // Leftover partial copies stay: a resumed server can be here without
        // the store lock, so one may belong to another process.
        snapshot(path, &snapshot_dir(path), &format!("schema-{version}")).map_err(|source| {
            StoreError::Snapshot {
                path: path.to_path_buf(),
                source,
            }
        })?;
    }
    // A server can run without the store lock on a filesystem that has none,
    // and no other SQLite program honors it.
    // Refuse to migrate a commit the snapshot may not hold.
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    check_writer(&tx, data_version, path)?;
    for (index, sql) in migrations
        .iter()
        .enumerate()
        .skip(usize::try_from(version).unwrap_or(0))
    {
        tx.execute_batch(sql)?;
        let next = i64::try_from(index + 1).unwrap_or(i64::MAX);
        tx.pragma_update(None, "user_version", next)?;
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests;
