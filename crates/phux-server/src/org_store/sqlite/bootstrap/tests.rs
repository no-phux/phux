//! The migration path past schema 1, which no released schema takes yet.

use std::error::Error;
use std::path::{Path, PathBuf};

use phux_core::{AuthorityId, InstanceId, Org, SessionKey, Stamp, Transition};
use rusqlite::Connection;

use super::super::SqliteOrgStore;
use super::{MIGRATIONS, StoreError, open_with};
use crate::org_store::OrgStore as _;

type Outcome = Result<(), Box<dyn Error>>;

/// The released schema and one that comes after it.
const NEXT: &[&str] = &[MIGRATIONS[0], "ALTER TABLE sessions ADD COLUMN added TEXT;"];

/// A schema 1 store holding one session, still open.
fn stored(path: &Path) -> Result<SqliteOrgStore, StoreError> {
    let mut store = SqliteOrgStore::open(path)?;
    store.import(&Org::new(
        AuthorityId::from_bytes([1; 16]),
        SessionKey::from_bytes([2; 16]),
        InstanceId::from_bytes([3; 16]),
        Stamp(1),
    ))?;
    Ok(store)
}

/// `user_version`, sessions, and whether the later column exists.
fn contents(path: &Path) -> rusqlite::Result<(i64, i64, bool)> {
    let conn = Connection::open(path)?;
    Ok((
        conn.pragma_query_value(None, "user_version", |row| row.get(0))?,
        conn.query_row("SELECT COUNT(*) FROM sessions", [], |row| row.get(0))?,
        conn.column_exists(None, "sessions", "added")?,
    ))
}

fn snapshots(path: &Path) -> std::io::Result<Vec<PathBuf>> {
    std::fs::read_dir(phux_work::snapshot::snapshot_dir(path))?
        .map(|entry| Ok(entry?.path()))
        .collect()
}

#[test]
fn a_migration_leaves_a_snapshot_with_the_wal_commits() -> Outcome {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("v1.sqlite3");
    // A second open connection keeps the import in the write-ahead file.
    let _older = stored(&path)?;
    drop(open_with(&path, NEXT)?);
    assert_eq!(contents(&path)?, (2, 1, true));
    let copies = snapshots(&path)?;
    assert_eq!(copies.len(), 1);
    assert_eq!(contents(&copies[0])?, (1, 1, false));
    drop(open_with(&path, NEXT)?);
    assert_eq!(snapshots(&path)?, copies);
    Ok(())
}

#[test]
fn a_failed_snapshot_stops_the_migration() -> Outcome {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("v1.sqlite3");
    drop(stored(&path)?);
    std::fs::write(dir.path().join("backups"), "in the way")?;
    let refused = open_with(&path, NEXT);
    let Err(err @ StoreError::Snapshot { .. }) = refused else {
        return Err(format!("expected a refusal, got {refused:?}").into());
    };
    let message = err.to_string();
    for named in [path.clone(), phux_work::snapshot::snapshot_dir(&path)] {
        assert!(message.contains(&*named.to_string_lossy()), "{message}");
    }
    assert_eq!(contents(&path)?, (1, 1, false));
    assert!(SqliteOrgStore::open(&path)?.load()?.is_some());
    Ok(())
}

#[test]
fn a_new_store_needs_no_snapshot() -> Outcome {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("v1.sqlite3");
    drop(open_with(&path, NEXT)?);
    assert!(!dir.path().join("backups").exists());
    Ok(())
}

/// The server's fence refuses every write after a foreign commit, so a
/// snapshot of a live store must not look like one.
#[test]
fn a_snapshot_does_not_disturb_a_live_writer() -> Outcome {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("v1.sqlite3");
    let mut store = stored(&path)?;
    let copy =
        phux_work::snapshot::snapshot(&path, &phux_work::snapshot::snapshot_dir(&path), "live")?;
    store.commit(&Transition::default(), 1, Stamp(2))?;
    assert!(store.load()?.is_some());
    assert_eq!(contents(&copy)?, (1, 1, false));
    Ok(())
}

/// Another program commits after the snapshot is published and before the
/// migration, so the snapshot misses its change.
#[test]
fn a_commit_after_the_snapshot_stops_the_migration() -> Outcome {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("v1.sqlite3");
    drop(stored(&path)?);
    let other = Connection::open(&path)?;
    other.execute_batch("BEGIN IMMEDIATE; UPDATE sessions SET name = 'changed';")?;
    let published = || {
        snapshots(&path)
            .unwrap_or_default()
            .iter()
            .any(|file| file.extension().is_some_and(|ext| ext == "sqlite3"))
    };
    let refused = std::thread::scope(|scope| {
        let opening = scope.spawn(|| open_with(&path, NEXT));
        while !opening.is_finished() && !published() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        other.execute_batch("COMMIT").map(|()| opening.join())
    })?;
    assert!(
        matches!(refused, Ok(Err(StoreError::StaleWriter(_)))),
        "{refused:?}"
    );
    assert_eq!(contents(&path)?, (1, 1, false));
    let name: String =
        Connection::open(&path)?.query_row("SELECT name FROM sessions", [], |row| row.get(0))?;
    assert_eq!(name, "changed");
    drop(open_with(&path, NEXT)?);
    assert_eq!(contents(&path)?, (2, 1, true), "a retry migrates");
    Ok(())
}
