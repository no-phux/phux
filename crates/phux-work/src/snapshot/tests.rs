//! Snapshots against real WAL databases in temporary directories.

use std::error::Error;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::{
    ATTEMPTS, Partial, SnapshotError, check_space, clear_stale_partials, open_read_only, snapshot,
    snapshot_dir, snapshot_in_use, snapshot_with,
};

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
    let copy = snapshot_with(&|| open_read_only(&path), &backups, "live", &mut || {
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
    let refused = snapshot_with(&|| open_read_only(&path), &backups, "live", &mut || {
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
    let dir = Path::new("/state/backups");
    assert!(check_space(dir, 10, Some(10)).is_ok());
    assert!(check_space(dir, 10, None).is_ok());
    let refused = check_space(dir, 10, Some(9)).map_err(|err| err.to_string());
    assert_eq!(
        refused,
        Err("snapshot needs 10 bytes free in /state/backups, 9 available".to_owned())
    );
}

/// Each case is a readable database that differs from the source in one of
/// the ways the check looks for.
#[test]
fn a_copy_that_does_not_match_is_not_published() -> Outcome {
    for damage in [
        "DELETE FROM early WHERE v = 'one'",
        "DROP TABLE early",
        "PRAGMA user_version = 8",
        "UPDATE early SET v = NULL;
         PRAGMA writable_schema = ON;
         UPDATE sqlite_schema SET sql = 'CREATE TABLE early (v TEXT NOT NULL)'
         WHERE name = 'early';",
    ] {
        let dir = tempfile::tempdir()?;
        let (path, _owner) = live_store(dir.path())?;
        let backups = snapshot_dir(&path);
        let mut damaged = 0;
        let refused = snapshot_with(&|| open_read_only(&path), &backups, "x", &mut || {
            for partial in names(&backups).unwrap_or_default() {
                Connection::open(partial)?.execute_batch(damage)?;
                damaged += 1;
            }
            Ok(())
        });
        assert_eq!(damaged, 1);
        assert!(
            matches!(refused, Err(SnapshotError::Damaged(_))),
            "{damage}: {refused:?}"
        );
        assert!(names(&backups)?.is_empty(), "{damage}");
    }
    Ok(())
}

#[test]
fn a_dropped_copy_takes_its_journal_with_it() -> Outcome {
    let dir = tempfile::tempdir()?;
    let partial = Partial::create(dir.path())?;
    let mut journal = partial.path.clone().into_os_string();
    journal.push("-journal");
    fs::write(journal, "")?;
    drop(partial);
    assert!(names(dir.path())?.is_empty());
    Ok(())
}

#[test]
fn clearing_leftovers_removes_only_unpublished_copies() -> Outcome {
    let dir = tempfile::tempdir()?;
    let (path, _owner) = live_store(dir.path())?;
    let backups = snapshot_dir(&path);
    let kept = snapshot(&path, &backups, "schema-7")?;
    let id = "0123456789abcdef0123456789abcdef";
    let other = backups.join(".mine.partial");
    fs::write(&other, "")?;
    fs::write(backups.join(format!(".{id}.partial")), "")?;
    fs::write(backups.join(format!(".{id}.partial-journal")), "")?;
    // A snapshot alone never clears: another process may own the partial.
    let second = snapshot(&path, &backups, "schema-7")?;
    assert_eq!(names(&backups)?.len(), 5);
    clear_stale_partials(&backups);
    let mut left = names(&backups)?;
    left.sort();
    let mut expected = vec![other, kept, second];
    expected.sort();
    assert_eq!(left, expected);
    Ok(())
}

/// Every file in `dir`, with its bytes and when it was written.
fn files(dir: &Path) -> std::io::Result<Vec<(PathBuf, Vec<u8>, std::time::SystemTime)>> {
    let mut files = Vec::new();
    for path in names(dir)? {
        files.push((
            path.clone(),
            fs::read(&path)?,
            fs::metadata(&path)?.modified()?,
        ));
    }
    files.sort();
    Ok(files)
}

/// Where [`another_process_has_a_store_open`] makes one, when it is run as
/// that process.
const OWNED: &str = "PHUX_WORK_TEST_OWNED";

/// SQLite shares its memory within a process, so only from another one can it
/// be told whether a copy touches it.
#[test]
fn another_process_has_a_store_open() -> Outcome {
    let Some(dir) = std::env::var_os(OWNED) else {
        return Ok(());
    };
    let (_, owner) = live_store(Path::new(&dir))?;
    fs::write(Path::new(&dir).join("ready"), "")?;
    // A line for each commit, until there are no more.
    for line in std::io::stdin().lines() {
        owner.execute("INSERT INTO early VALUES (?1)", [line?])?;
        fs::write(Path::new(&dir).join("done"), "")?;
    }
    Ok(())
}

fn wait_for(path: &Path) -> Outcome {
    for _ in 0..1000 {
        if path.exists() {
            fs::remove_file(path)?;
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Err(format!("{} never came", path.display()).into())
}

#[test]
fn a_store_in_use_is_copied_whole_and_not_touched() -> Outcome {
    use std::io::Write as _;

    // A name that would mean something else in an address.
    let dir = tempfile::Builder::new().prefix("a b?c%41#").tempdir()?;
    let copies = tempfile::tempdir()?;
    let mut owner = std::process::Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "snapshot::tests::another_process_has_a_store_open",
        ])
        .env(OWNED, dir.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()?;
    let mut commits = owner.stdin.take().ok_or("no stdin")?;
    wait_for(&dir.path().join("ready"))?;
    let path = dir.path().join("store.sqlite3");
    let before = files(dir.path())?;
    assert_eq!(before.len(), 3, "the store and two files beside it");
    let copy = snapshot_in_use(&path, copies.path(), "live")?;
    assert!(files(dir.path())? == before, "something was touched");
    assert_eq!(early(&copy)?, 2);

    // The owner notices nothing, and its next commit is in the next copy.
    writeln!(commits, "four")?;
    wait_for(&dir.path().join("done"))?;
    let before = files(dir.path())?;
    let copy = snapshot_in_use(&path, copies.path(), "live")?;
    assert!(files(dir.path())? == before, "something was touched");
    assert_eq!(early(&copy)?, 3);

    // Killed, it leaves its files. Nobody has them open: refused.
    owner.kill()?;
    owner.wait()?;
    fs::remove_file(path.with_extension("sqlite3-shm"))?;
    let before = files(dir.path())?;
    let refused = snapshot_in_use(&path, copies.path(), "live");
    assert!(
        matches!(refused, Err(SnapshotError::Sqlite(_))),
        "{refused:?}"
    );
    assert!(files(dir.path())? == before, "something was touched");
    Ok(())
}
