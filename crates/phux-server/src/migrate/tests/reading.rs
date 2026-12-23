//! Reading a copy of a store: what a later 1.x wrote, damage, and files that
//! are no copy.

use phux_core::block::{Facts, Home, RunState};
use phux_core::*;

use super::org::resource_key as key;
use super::*;

use super::world::{World, running};

/// Two rows may name one record, and a row may be under another's key. 1.x
/// starts on both and says nothing.
#[test]
fn a_row_under_a_wrong_key_is_said_and_read_as_1x_reads_it() -> Checked {
    let mut world = World::new();
    world.add(ResourceKind::Terminal, 1, None).name = Some("first".to_owned());
    let dir = tempfile::tempdir()?;
    let path = stored(&world.org()?, dir.path())?;
    let db = rusqlite::Connection::open(&path)?;
    let copy = |name: &str, row: u8| {
        db.execute(
            "INSERT INTO resources SELECT ?1, session, kind, exec_state, revision,
                replace(record, 'first', ?2) FROM resources WHERE rowid = 1",
            rusqlite::params![[row; 16].as_slice(), name],
        )
    };
    // Before the other by its key, and after it in the order they were stored.
    copy("second", 0)?;
    let read = || Old::read(&path, source("t"));
    let new = convert(&read()?, &Standing::new())?;
    // A server writes ahead, so it gets a file of its own.
    let used = dir.path().join("used.sqlite3");
    std::fs::copy(&path, &used)?;
    let mut server = SqliteOrgStore::open(&used)?;
    let loaded = server.load()?.ok_or("nothing")?;
    let theirs = loaded.restore(InstanceId::from_bytes([0; 16]))?;
    let name = block(&new.seed.rows, key(0))?.name.clone();
    assert_eq!(name.as_deref(), Some("second"));
    assert_eq!(
        theirs.resource(&key(0)).and_then(|row| row.name.clone()),
        name
    );
    let said = |note: &&Note| {
        matches!(
            note,
            Note::Misfiled {
                table: "resource",
                is_double: true,
                ..
            }
        )
    };
    assert_eq!(new.report.notes.iter().filter(said).count(), 1);
    db.execute("DELETE FROM resources WHERE rowid = 1", [])?;
    let new = convert(&read()?, &Standing::new())?;
    let said = |note: &&Note| {
        matches!(
            note,
            Note::Misfiled {
                is_double: false,
                ..
            }
        )
    };
    assert_eq!(new.report.notes.iter().filter(said).count(), 1);
    Ok(())
}

/// What a later 1.x added is kept as it was, and nothing is guessed about it.
#[test]
fn what_only_a_later_1x_knows_is_kept() -> Checked {
    let mut world = World::new();
    for _ in 0..3 {
        world.add(ResourceKind::Terminal, 1, None).activation = Some(running(4));
    }
    world.add(ResourceKind::Document, 1, Some(0));
    world.tab(1, &[0, 1, 2]);
    let dir = tempfile::tempdir()?;
    let path = stored(&world.org()?, dir.path())?;
    let db = rusqlite::Connection::open(&path)?;
    let row = |n: usize| -> Checked<String> {
        let sql = "SELECT record FROM resources WHERE key = ?1";
        Ok(db.query_row(sql, [key(n).as_bytes().as_slice()], |row| row.get(0))?)
    };
    let put = |n: usize, text: &str| -> Checked {
        let sql = "UPDATE resources SET record = ?1 WHERE key = ?2";
        let key = key(n);
        let args = rusqlite::params![text, key.as_bytes().as_slice()];
        assert_eq!(db.execute(sql, args)?, 1);
        Ok(())
    };
    let kind = row(0)?.replace(r#""kind":"terminal""#, r#""kind":"web_page","more":[1]"#);
    put(0, &kind)?;
    let launch = r#"{"vm":{"image":"x","b":1,"a":2}}"#;
    put(
        1,
        &row(1)?.replace(r#""launch":null"#, &format!(r#""launch":{launch}"#)),
    )?;
    let new = convert(&Old::read(&path, source("t"))?, &Standing::new())?;
    let rows = &new.seed.rows;

    let page = block(rows, key(0))?;
    assert_eq!(page.made_by.creator.as_str(), "unknown.v1");
    assert_eq!(page.made_by.flavor.as_str(), "web-page");
    let facts = Facts {
        can_be_bound_to: true,
        ..Facts::UNSEEN
    };
    assert_eq!(page.facts.known, facts);
    assert_eq!(
        page.run.as_ref().map(|run| run.state),
        Some(RunState::Running)
    );
    assert_eq!(page.home, Home::Here);
    let options = |n| new.seed.payloads[&block_key(key(n))].options.clone();
    assert_eq!(
        (&*options(0).format, &options(0).bytes[..]),
        (ROW, kind.as_bytes())
    );
    assert_eq!(
        (&*options(1).format, &options(1).bytes[..]),
        (LAUNCH, launch.as_bytes())
    );
    assert_eq!(block(rows, key(3))?.bound_to, Some(block_key(key(0))));
    assert_eq!(tab_blocks(rows).into_values().flatten().count(), 3);
    let said = new.report.to_string();
    assert!(said.contains("\"web_page\"") && said.contains("only a later 1.x knows how"));

    // Damage is not news.
    for damaged in [
        kind.replace(r#""revision":1"#, r#""revision":"x""#),
        kind.replace(r#""kind":"web_page""#, r#""kind":7"#),
        row(2)?.replace(r#""launch":null"#, r#""launch":{"terminal":7}"#),
        row(2)?.replace(r#""state":"running""#, r#""state":"flying""#),
        "{".to_owned(),
    ] {
        put(2, &damaged)?;
        let refused = Old::read(&path, source("t"));
        assert!(
            matches!(refused, Err(super::super::Error::Record { .. })),
            "{damaged}"
        );
    }
    Ok(())
}

#[test]
fn what_is_no_snapshot_of_a_1x_store_is_refused() -> Checked {
    use super::super::Error;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("v1.sqlite3");
    let read = || Old::read(&path, source("t"));
    assert!(matches!(read(), Err(Error::Io(_))));
    assert!(!path.exists());
    // A server's own file, which may lack what it wrote last.
    let store = SqliteOrgStore::open(&path)?;
    assert!(matches!(read(), Err(Error::NotACopy)));
    drop(store);
    assert!(matches!(read(), Err(Error::NotACopy)));
    let db = rusqlite::Connection::open(&path)?;
    db.pragma_update(None, "journal_mode", "DELETE")?;
    assert!(matches!(read(), Err(Error::Empty)));
    for schema in [0, 2] {
        db.pragma_update(None, "user_version", schema)?;
        assert!(matches!(read(), Err(Error::Schema(found)) if found == schema));
    }
    std::fs::write(&path, "not a store")?;
    assert!(matches!(read(), Err(Error::Sqlite(_))));
    Ok(())
}

/// 1.x reads only the records, so what stands in the key column is nothing
/// it, or this, may stop at.
#[test]
fn a_store_with_no_usable_row_keys_still_converts() -> Checked {
    let mut world = World::new();
    world.add(ResourceKind::Terminal, 1, None).name = Some("kept".to_owned());
    let dir = tempfile::tempdir()?;
    let path = stored(&world.org()?, dir.path())?;
    let db = rusqlite::Connection::open(&path)?;
    let row: String = db.query_row("SELECT record FROM resources", [], |row| row.get(0))?;
    for wrong in ["'text'", "x''", "7"] {
        db.execute_batch(&format!("UPDATE resources SET key = {wrong}"))?;
        let new = convert(&Old::read(&path, source("t"))?, &Standing::new())?;
        assert_eq!(block(&new.seed.rows, key(0))?.name.as_deref(), Some("kept"));
        let said = |note: &&Note| matches!(note, Note::Misfiled { .. });
        assert_eq!(new.report.notes.iter().filter(said).count(), 1, "{wrong}");
    }
    // An unknown one and, stored later, an ordinary one of the same key.
    let unknown = row.replace(r#""kind":"terminal""#, r#""kind":"web_page""#);
    db.execute("UPDATE resources SET record = ?1", [unknown])?;
    let insert = "INSERT INTO resources SELECT x'01', session, kind, exec_state, revision, ?1
                  FROM resources";
    db.execute(insert, [row])?;
    let new = convert(&Old::read(&path, source("t"))?, &Standing::new())?;
    let creator = block(&new.seed.rows, key(0))?.made_by.creator.to_string();
    assert_eq!(creator, "phux.terminal");
    Ok(())
}
