//! Real SQLite upgrades and downgrade fencing for work records.
use rusqlite::params;

use super::{Error, Store, schema};
use crate::{OpaqueId, old_tasks};

fn catalog(conn: &rusqlite::Connection) -> Vec<String> {
    let mut statement = conn
        .prepare(
            "SELECT name || ' ' || COALESCE(sql, '')
             FROM sqlite_master
             WHERE name NOT LIKE 'sqlite_%'
             ORDER BY 1",
        )
        .expect("catalog");
    statement
        .query_map([], |row| row.get(0))
        .expect("query")
        .collect::<Result<Vec<_>, _>>()
        .expect("rows")
}

#[test]
fn a_version_1_store_migrates_to_2_without_ddl() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("work-v1.sqlite");
    let before = {
        let conn = rusqlite::Connection::open(&path).expect("sqlite");
        schema::install_version_one(&conn).expect("v1");
        let id = OpaqueId::generate().expect("id");
        conn.execute(
            "INSERT INTO objective (
                id, repo, alias_number, display_alias, title, description,
                state, revision, created_at, updated_at, archived
             ) VALUES (?1, 'phux', 1, 'phux/1', 'Billing', '', 'failed', 1, ?2, ?2, 0)",
            params![id.as_slice(), "2020-01-01T00:00:00Z"],
        )
        .expect("row");
        catalog(&conn)
    };
    let store = Store::open_as(&path, 2).expect("migrate to v2");
    assert_eq!(store.user_version().expect("version"), 2);
    drop(store);
    let tasks = old_tasks(&path).expect("tasks");
    assert_eq!(tasks[0].alias, "phux/1");
    assert_eq!(tasks[0].state, "failed");
    let conn = rusqlite::Connection::open(&path).expect("sqlite");
    assert_eq!(catalog(&conn), before);
    let version: i64 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("version");
    assert_eq!(version, 2);
}

#[test]
fn v2_migration_preserves_the_binding_without_guessing_an_execution() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("work-v2.sqlite");
    let old = Store::open_as(&path, 2).expect("v2");
    let task = OpaqueId::generate().expect("task id");
    old.conn
        .execute(
            "INSERT INTO objective (
                id, repo, alias_number, display_alias, title, description,
                state, revision, created_at, updated_at, archived
             ) VALUES (?1, 'phux', 1, 'phux/1', 'One', '', 'todo', 1, ?2, ?2, 0)",
            params![task.as_slice(), "2020-01-01T00:00:00Z"],
        )
        .expect("task");
    let run = OpaqueId::generate().expect("run id");
    let binding = OpaqueId::generate().expect("binding id");
    old.conn
        .execute(
            "INSERT INTO run (id, objective_id, ordinal, agent_kind, state)
             VALUES (?1, ?2, 1, 'fake', 'running')",
            params![run.as_slice(), task.as_slice()],
        )
        .expect("legacy run");
    old.conn
        .execute(
            "INSERT INTO binding (id, run_id, terminal_id, session_key, worktree_path, branch)
             VALUES (?1, ?2, '7', 'old-session', '/tmp/mission', 'mission/1')",
            params![binding.as_slice(), run.as_slice()],
        )
        .expect("legacy binding");
    drop(old);
    let migrated = Store::open(&path).expect("migrate");
    let bound = migrated
        .conn
        .query_row(
            "SELECT run_id, terminal_id, session_key, execution FROM binding",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("binding");
    let kept = (
        run.as_slice().to_vec(),
        Some("7".to_owned()),
        Some("old-session".to_owned()),
        None::<String>,
    );
    assert_eq!(bound, kept);
    let guessed: i64 = migrated
        .conn
        .query_row("SELECT count(*) FROM launch_intent", [], |row| row.get(0))
        .expect("intents");
    assert_eq!(guessed, 0);
    drop(migrated);
    assert!(matches!(
        Store::open_as(&path, 2),
        Err(Error::UnsupportedSchema {
            found: 3,
            supported: 2
        })
    ));
}

/// A version `version` store with one task, closed.
fn old_store(path: &std::path::Path, version: i64) -> Result<(), Box<dyn std::error::Error>> {
    if version == 1 {
        schema::install_version_one(&rusqlite::Connection::open(path)?)?;
    } else {
        drop(Store::open_as(path, version)?);
    }
    rusqlite::Connection::open(path)?.execute(
        "INSERT INTO objective (
            id, repo, alias_number, display_alias, title, description,
            state, revision, created_at, updated_at, archived
         ) VALUES (randomblob(16), 'phux', 1, 'phux/1', 'Kept', '', 'todo', 1, '', '', 0)",
        [],
    )?;
    Ok(())
}

/// The `user_version`, task titles and tables of the store at `path`.
fn contents(
    path: &std::path::Path,
) -> Result<(i64, String, Vec<String>), Box<dyn std::error::Error>> {
    let conn = rusqlite::Connection::open(path)?;
    let title = conn.query_row("SELECT title FROM objective", [], |row| row.get(0))?;
    Ok((schema::user_version(&conn)?, title, catalog(&conn)))
}

#[test]
fn migrating_an_old_work_store_leaves_a_snapshot() -> Result<(), Box<dyn std::error::Error>> {
    for version in [1, 2] {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("work-v1.sqlite");
        old_store(&path, version)?;
        let before = contents(&path)?;
        let backups = crate::snapshot::snapshot_dir(&path);
        std::fs::create_dir_all(&backups)?;
        let stale = backups.join(".0123456789abcdef0123456789abcdef.partial");
        std::fs::write(&stale, "left by a crash")?;
        assert_eq!(Store::open(&path)?.user_version()?, 3);
        assert!(!stale.exists());
        let copies: Vec<_> = std::fs::read_dir(&backups)?.collect::<Result<_, _>>()?;
        assert_eq!(copies.len(), 1);
        assert_eq!(contents(&copies[0].path())?, before);
        drop(Store::open(&path)?);
        assert_eq!(
            std::fs::read_dir(&backups)?.count(),
            1,
            "a current store is not copied"
        );
    }
    Ok(())
}

#[test]
fn a_failed_snapshot_stops_the_migration() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("work-v1.sqlite");
    old_store(&path, 2)?;
    let before = contents(&path)?;
    std::fs::write(dir.path().join("backups"), "in the way")?;
    let refused = Store::open(&path);
    let Err(Error::Store(message)) = refused else {
        return Err(format!("expected a refusal, got {refused:?}").into());
    };
    for named in [path.clone(), crate::snapshot::snapshot_dir(&path)] {
        assert!(message.contains(&*named.to_string_lossy()), "{message}");
    }
    assert_eq!(contents(&path)?, before);
    std::fs::remove_file(dir.path().join("backups"))?;
    assert_eq!(Store::open(&path)?.user_version()?, 3);
    Ok(())
}

/// The `sqlite3` command line and the like ignore the store's flock. One
/// commits here after the snapshot is published and before the migration.
#[test]
fn a_commit_after_the_snapshot_stops_the_migration() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("work-v1.sqlite");
    old_store(&path, 2)?;
    let backups = crate::snapshot::snapshot_dir(&path);
    let other = rusqlite::Connection::open(&path)?;
    other.execute_batch("BEGIN IMMEDIATE; UPDATE objective SET title = 'Changed';")?;
    let refused = std::thread::scope(|scope| {
        let opening = scope.spawn(|| Store::open(&path));
        while !opening.is_finished() && !published(&backups) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        other.execute_batch("COMMIT").map(|()| opening.join())
    })?;
    assert!(
        matches!(&refused, Ok(Err(Error::Store(why))) if why.contains("another program")),
        "{refused:?}"
    );
    let (version, title, _) = contents(&path)?;
    assert_eq!((version, title.as_str()), (2, "Changed"));
    assert_eq!(Store::open(&path)?.user_version()?, 3, "a retry migrates");
    Ok(())
}

/// Whether `dir` holds a finished snapshot.
fn published(dir: &std::path::Path) -> bool {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| entry.path().extension().is_some_and(|ext| ext == "sqlite3"))
}
