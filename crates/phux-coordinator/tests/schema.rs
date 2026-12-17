//! Schema version fence, durability pragmas, file modes, and corruption.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "test assertions"
)]

mod support;

use std::sync::Arc;

use phux_coordinator::{Coordinator, Error, LocalWitness, ManualClock};
use rusqlite::{Connection, OpenFlags};
use support::{START, Setup, all_events, create_objective, lock_path, mode, principal, submit};

#[test]
fn fresh_store_creates_private_schema_v1_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    let nested = dir.path().join("nested/deep");
    let path = nested.join("coordinator-v1.sqlite");
    let clock = Arc::new(ManualClock::new(START));
    let witness = LocalWitness::new().expect("witness");
    let mut coordinator = Coordinator::open_with_clock(&path, clock).expect("open");
    let guard = coordinator.activate(&witness).expect("activate");
    let actor = principal();
    submit(
        &mut coordinator,
        &guard,
        actor,
        create_objective(phux_coordinator::ObjectiveId::generate().expect("objective")),
    );

    assert_eq!(mode(&path), 0o600, "store file is private");
    assert_eq!(mode(&lock_path(&path)), 0o600, "lock file is private");
    assert_eq!(mode(&nested), 0o700, "created parent is private");

    let reader = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("read-only connection while writer holds the lock");
    let version: i64 = reader
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("user_version");
    assert_eq!(version, 1);
    let journal: String = reader
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .expect("journal_mode");
    assert!(
        journal.eq_ignore_ascii_case("wal"),
        "journal_mode is {journal}"
    );
    let authority_rows: i64 = reader
        .query_row("SELECT count(*) FROM authority", [], |row| row.get(0))
        .expect("authority row");
    assert_eq!(authority_rows, 1);
    drop(reader);
    assert_eq!(all_events(&coordinator, &guard).len(), 1);
}

#[test]
fn newer_schema_version_is_refused_without_rewriting_the_file() {
    let setup = Setup::new();
    {
        let mut coordinator = setup.open();
        let guard = setup.activate(&mut coordinator);
        let actor = principal();
        submit(
            &mut coordinator,
            &guard,
            actor,
            create_objective(phux_coordinator::ObjectiveId::generate().expect("objective")),
        );
    }
    {
        let conn = Connection::open(&setup.path).expect("raw open");
        conn.pragma_update(None, "user_version", 2)
            .expect("bump user_version");
    }
    let before = std::fs::read(&setup.path).expect("store bytes");
    let refused = Coordinator::try_open(&setup.path);
    assert!(
        matches!(
            refused,
            Err(Error::UnsupportedSchema {
                found: 2,
                supported: 1
            })
        ),
        "{refused:?}"
    );
    let after = std::fs::read(&setup.path).expect("store bytes");
    assert_eq!(before, after, "refused open must not rewrite the store");
}

#[test]
fn garbage_file_is_reported_as_corrupt_not_rebuilt() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("coordinator-v1.sqlite");
    let garbage = b"this is not a sqlite database at all";
    std::fs::write(&path, garbage).expect("write garbage");
    let refused = Coordinator::try_open(&path);
    assert!(
        matches!(refused, Err(Error::Corrupt(_) | Error::Sqlite(_))),
        "{refused:?}"
    );
    assert_eq!(
        std::fs::read(&path).expect("bytes"),
        garbage,
        "corrupt store must not be overwritten"
    );
}

#[test]
fn truncated_store_fails_closed() {
    let setup = Setup::new();
    {
        let mut coordinator = setup.open();
        let guard = setup.activate(&mut coordinator);
        let actor = principal();
        submit(
            &mut coordinator,
            &guard,
            actor,
            create_objective(phux_coordinator::ObjectiveId::generate().expect("objective")),
        );
    }
    let original = std::fs::read(&setup.path).expect("store bytes");
    let truncated = &original[..original.len() / 3];
    std::fs::write(&setup.path, truncated).expect("truncate store");
    let refused = Coordinator::try_open(&setup.path);
    assert!(
        matches!(refused, Err(Error::Corrupt(_) | Error::Sqlite(_))),
        "{refused:?}"
    );
    assert_eq!(
        std::fs::read(&setup.path).expect("store bytes"),
        truncated,
        "failed open leaves the damaged bytes untouched"
    );
}

#[test]
fn unversioned_sqlite_with_foreign_tables_is_refused_as_corrupt() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("coordinator-v1.sqlite");
    {
        let conn = Connection::open(&path).expect("raw open");
        conn.execute_batch(
            "CREATE TABLE not_coordinator (x INTEGER); INSERT INTO not_coordinator VALUES (1);",
        )
        .expect("foreign schema");
    }
    let refused = Coordinator::try_open(&path);
    assert!(matches!(refused, Err(Error::Corrupt(_))), "{refused:?}");
}

#[test]
fn tampered_event_payload_is_reported_typed_at_open() {
    let setup = Setup::new();
    let objective_id = phux_coordinator::ObjectiveId::generate().expect("objective");
    {
        let mut coordinator = setup.open();
        let guard = setup.activate(&mut coordinator);
        let actor = principal();
        submit(
            &mut coordinator,
            &guard,
            actor,
            create_objective(objective_id),
        );
    }
    {
        let conn = Connection::open(&setup.path).expect("raw open");
        let changed = conn
            .execute(
                "UPDATE event SET payload = ?1 WHERE seq = 1",
                ["{\"record\":\"objective\",\"id\":\"bad\"}"],
            )
            .expect("tamper payload");
        assert_eq!(changed, 1);
    }
    let refused = Coordinator::try_open(&setup.path);
    assert!(
        matches!(refused, Err(Error::Json(_) | Error::Corrupt(_))),
        "{refused:?}"
    );
}

#[test]
fn tampered_event_columns_disagreeing_with_payload_are_corrupt() {
    let setup = Setup::new();
    let objective_id = phux_coordinator::ObjectiveId::generate().expect("objective");
    {
        let mut coordinator = setup.open();
        let guard = setup.activate(&mut coordinator);
        let actor = principal();
        submit(
            &mut coordinator,
            &guard,
            actor,
            create_objective(objective_id),
        );
    }
    {
        let conn = Connection::open(&setup.path).expect("raw open");
        let changed = conn
            .execute("UPDATE event SET revision = 2 WHERE seq = 1", [])
            .expect("tamper revision");
        assert_eq!(changed, 1);
    }
    let refused = Coordinator::try_open(&setup.path);
    assert!(matches!(refused, Err(Error::Corrupt(_))), "{refused:?}");
}

#[test]
fn reopening_keeps_the_same_lineage_and_schema_version() {
    let setup = Setup::new();
    let lineage = {
        let mut coordinator = setup.open();
        let guard = setup.activate(&mut coordinator);
        let actor = principal();
        submit(
            &mut coordinator,
            &guard,
            actor,
            create_objective(phux_coordinator::ObjectiveId::generate().expect("objective")),
        );
        coordinator.coordinator_id()
    };
    let reopened = setup.open();
    assert_eq!(reopened.coordinator_id(), lineage);
    assert_eq!(reopened.project().objectives().len(), 1);
}
