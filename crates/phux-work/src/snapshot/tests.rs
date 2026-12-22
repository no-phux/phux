//! Snapshots against real WAL databases in temporary directories.

use std::error::Error;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::{ATTEMPTS, SnapshotError, check_space, snapshot, snapshot_dir, snapshot_with};

type Outcome = Result<(), Box<dyn Error>>;

/// A WAL store with one row checkpointed into the main file and one commit
/// that exists only in the write-ahead file.
fn live_store(dir: &Path) -> rusqlite::Result<(PathBuf, Connection)> {
    let path = dir.join("store.sqlite3");
    let conn = Connection::open(&path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "wal_autocheckpoint", 0)?;
    conn.execute_batch(
        "CREATE TABLE early (v TEXT);
         INSERT INTO early VALUES ('one');
         PRAGMA user_version = 7;
         PRAGMA wal_checkpoint(TRUNCATE);
         CREATE TABLE \"la\"\"te\" (id INTEGER PRIMARY KEY AUTOINCREMENT, v TEXT);
         INSERT INTO \"la\"\"te\" (v) VALUES ('two');
         INSERT INTO early VALUES ('three');",
    )?;
    Ok((path, conn))
}

fn data_version(conn: &Connection) -> rusqlite::Result<i64> {
    conn.pragma_query_value(None, "data_version", |row| row.get(0))
}

fn early(path: &Path) -> rusqlite::Result<i64> {
    Connection::open(path)?.query_row("SELECT COUNT(*) FROM early", [], |row| row.get(0))
}

fn names(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    fs::read_dir(dir)?.map(|entry| Ok(entry?.path())).collect()
}

fn wal(path: &Path) -> PathBuf {
    path.with_extension("sqlite3-wal")
}

#[test]
fn a_snapshot_includes_commits_still_in_the_wal() -> Outcome {
    let dir = tempfile::tempdir()?;
    let (path, owner) = live_store(dir.path())?;
    // A reader on an older state blocks any checkpoint of the next commit.
    let reader = Connection::open(&path)?;
    reader.execute_batch("BEGIN; SELECT * FROM early;")?;
    owner.execute("INSERT INTO early VALUES ('four')", [])?;
    let copy = snapshot(&path, &snapshot_dir(&path), "schema-7")?;
    assert_eq!(early(&copy)?, 3);
    let conn = Connection::open(&copy)?;
    let late: String = conn.query_row("SELECT v FROM \"la\"\"te\"", [], |row| row.get(0))?;
    assert_eq!(late, "two");
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    assert_eq!(version, 7);
    Ok(())
}

/// No connection is open and the write-ahead file was never folded in, as
/// after a crash. The snapshot must be the last connection to close without
/// checkpointing the source.
#[test]
fn a_store_left_by_a_crash_is_copied_and_left_alone() -> Outcome {
    let dir = tempfile::tempdir()?;
    let (live, _owner) = live_store(dir.path())?;
    let crashed = dir.path().join("crashed.sqlite3");
    fs::copy(&live, &crashed)?;
    fs::copy(wal(&live), wal(&crashed))?;
    let before = (fs::read(&crashed)?, fs::read(wal(&crashed))?);
    let copy = snapshot(&crashed, &snapshot_dir(&crashed), "schema-7")?;
    assert_eq!(early(&copy)?, 2);
    assert_eq!((fs::read(&crashed)?, fs::read(wal(&crashed))?), before);
    Ok(())
}

#[test]
fn a_snapshot_does_not_disturb_a_live_writer() -> Outcome {
    let dir = tempfile::tempdir()?;
    let (path, owner) = live_store(dir.path())?;
    let version = data_version(&owner)?;
    let before = (fs::read(&path)?, fs::read(wal(&path))?);
    owner.execute_batch("BEGIN IMMEDIATE; INSERT INTO early VALUES ('uncommitted');")?;
    let copy = snapshot(&path, &snapshot_dir(&path), "live")?;
    assert_eq!(early(&copy)?, 2, "only committed rows");
    assert_eq!((fs::read(&path)?, fs::read(wal(&path))?), before);
    owner.execute_batch("COMMIT")?;
    assert_eq!(data_version(&owner)?, version, "no foreign write");
    assert_eq!(early(&path)?, 3);
    Ok(())
}

#[test]
fn a_second_snapshot_keeps_the_first() -> Outcome {
    let dir = tempfile::tempdir()?;
    let (path, owner) = live_store(dir.path())?;
    let backups = snapshot_dir(&path);
    let first = snapshot(&path, &backups, "schema-7")?;
    let kept = fs::read(&first)?;
    owner.execute("INSERT INTO early VALUES ('four')", [])?;
    let second = snapshot(&path, &backups, "schema-7")?;
    assert_ne!(first, second);
    assert_eq!(fs::read(&first)?, kept);
    assert_eq!((early(&first)?, early(&second)?), (2, 3));
    Ok(())
}

#[test]
fn a_snapshot_is_owner_only() -> Outcome {
    let dir = tempfile::tempdir()?;
    let (path, _owner) = live_store(dir.path())?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644))?;
    let backups = snapshot_dir(&path);
    let copy = snapshot(&path, &backups, "schema-7")?;
    let mode = |path: &Path| fs::metadata(path).map(|meta| meta.permissions().mode() & 0o777);
    assert_eq!(mode(&copy)?, 0o600);
    assert_eq!(mode(&backups)?, 0o700);
    assert_eq!(names(&backups)?, [copy], "nothing else is left behind");
    Ok(())
}

#[test]
fn a_commit_during_the_copy_is_copied_again() -> Outcome {
    let dir = tempfile::tempdir()?;
    let (path, owner) = live_store(dir.path())?;
    let backups = snapshot_dir(&path);
    let mut writes = vec!["INSERT INTO early VALUES ('during')"];
    let copy = snapshot_with(&path, &backups, "live", &mut || {
        writes.pop().map_or(Ok(()), |sql| owner.execute_batch(sql))
    })?;
    assert_eq!(early(&copy)?, 3);
    assert_eq!(names(&backups)?, [copy]);
    Ok(())
}

#[test]
fn a_store_that_never_settles_is_refused() -> Outcome {
    let dir = tempfile::tempdir()?;
    let (path, owner) = live_store(dir.path())?;
    let backups = snapshot_dir(&path);
    let mut copies = 0;
    let refused = snapshot_with(&path, &backups, "live", &mut || {
        copies += 1;
        owner.execute_batch("INSERT INTO early VALUES ('again')")
    });
    assert!(
        matches!(refused, Err(SnapshotError::Changing)),
        "{refused:?}"
    );
    assert_eq!(copies, ATTEMPTS);
    assert!(names(&backups)?.is_empty());
    Ok(())
}

#[test]
fn a_damaged_or_missing_source_publishes_nothing() -> Outcome {
    let dir = tempfile::tempdir()?;
    let missing = dir.path().join("missing.sqlite3");
    assert!(snapshot(&missing, &snapshot_dir(&missing), "x").is_err());
    assert!(!missing.exists());

    let path = dir.path().join("store.sqlite3");
    let conn = Connection::open(&path)?;
    conn.execute_batch(
        "CREATE TABLE early (v TEXT);
         CREATE INDEX early_v ON early(v);
         INSERT INTO early VALUES ('one'), ('two');
         PRAGMA writable_schema = ON;
         UPDATE sqlite_schema SET rootpage = 99 WHERE name = 'early';",
    )?;
    drop(conn);
    let backups = snapshot_dir(&path);
    assert!(snapshot(&path, &backups, "x").is_err());
    assert!(names(&backups)?.is_empty());
    Ok(())
}

#[test]
fn a_label_cannot_leave_the_directory() -> Outcome {
    let dir = tempfile::tempdir()?;
    let (path, _owner) = live_store(dir.path())?;
    for label in ["", "../up", "a/b", "."] {
        assert!(snapshot(&path, &snapshot_dir(&path), label).is_err());
    }
    assert!(!snapshot_dir(&path).exists());
    Ok(())
}

#[test]
fn a_full_disk_is_refused_before_copying() {
    assert!(check_space(10, Some(10)).is_ok());
    assert!(check_space(10, None).is_ok());
    assert!(matches!(
        check_space(10, Some(9)),
        Err(SnapshotError::NoSpace {
            needed: 10,
            available: 9
        })
    ));
}
