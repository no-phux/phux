//! What the server under test made of a 1.x store, next to what
//! `phux_server::migrate` makes of it: every session, tab and block.

use std::os::unix::fs::MetadataExt as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use phux_core::block::{Block, Opaque, Rows};
use phux_core::{ResourceKey, Revision, SessionKey, Stamp};
use phux_server::migrate::{Arrived, Standing, arrive};
use phux_server::org_store::v2::Store;
use rusqlite::{Connection, params};

use super::*;

/// Where the server under test keeps what it has.
fn new_store(here: &Computer) -> Result<PathBuf, Box<dyn Error>> {
    let mut todo = vec![here.home.path().join("state")];
    while let Some(dir) = todo.pop() {
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path.is_dir() {
                todo.push(path);
            } else if path.ends_with("v2.sqlite3") {
                return Ok(path);
            }
        }
    }
    Err("no store".into())
}

/// Without what a start changes: a shell begins, and its block and session count that.
fn plain_rows(mut rows: Rows) -> Rows {
    for block in &mut rows.blocks {
        block.run = None;
        block.revision = Revision(0);
    }
    for session in &mut rows.sessions {
        (session.revision, session.view) = (Revision(0), 0);
    }
    rows.receipts.clear();
    rows.blocks.sort_by_key(|block| block.key);
    rows.sessions.sort_by_key(|session| session.key);
    rows.tabs.sort_by_key(|tab| tab.key);
    rows
}

fn options(store: &Store, block: &Block) -> Result<Option<Opaque>, Box<dyn Error>> {
    Ok(store.payload(block.key)?.map(|payload| payload.options))
}

/// JSON may have its fields in another order.
fn read(options: Option<&Opaque>) -> Result<Option<(String, Value)>, Box<dyn Error>> {
    let read = |one: &Opaque| {
        Ok::<_, serde_json::Error>((
            one.format.to_string(),
            serde_json::from_slice::<Value>(&one.bytes)?,
        ))
    };
    Ok(options.map(read).transpose()?)
}

/// Starts the server for the first time, ends it, and holds what it has to
/// what Rust makes of the same store.
fn begins_with_the_same(here: &Computer, expected: &Arrived) -> Tested {
    let before = all_of_1x(here)?;
    here.does(&["server", "--ensure", "--no-seed"])?;
    let along = came(here)?;
    here.does(&["server", "stop", "--yes"])?;
    assert_eq!(all_of_1x(here)?, before);
    let wanted = expected.along;
    assert_eq!(
        along,
        json!({
            "sessions": wanted.sessions, "tabs": wanted.tabs, "panes": wanted.panes,
            "left": { "elsewhere": wanted.elsewhere, "others": wanted.others },
            "why_nothing": null,
        })
    );
    let opened = Store::open(&new_store(here)?, Stamp(0))?;
    for block in &expected.seed.rows.blocks {
        let ours = options(&opened.store, block)?;
        let theirs = expected.seed.payloads.get(&block.key).map(|p| &p.options);
        assert_eq!(read(ours.as_ref())?, read(theirs)?, "{}", block.alias.0);
    }
    let (ours, theirs) = (
        plain_rows(opened.model.into_rows()),
        plain_rows(expected.seed.rows.clone()),
    );
    assert_eq!(
        (ours.host, ours.intake, ours.next_alias),
        (theirs.host, theirs.intake, theirs.next_alias)
    );
    assert_eq!(ours.sessions, theirs.sessions);
    assert_eq!(ours.tabs, theirs.tabs);
    assert_eq!(ours.blocks.len(), theirs.blocks.len());
    for (ours, theirs) in ours.blocks.iter().zip(&theirs.blocks) {
        assert_eq!(ours, theirs);
    }
    Ok(())
}

fn rust_makes(here: &Computer) -> Result<Arrived, Box<dyn Error>> {
    Ok(arrive(
        &folder(here).join("v1.sqlite3"),
        &Standing::default(),
    )?)
}

fn store_of(here: &Computer) -> rusqlite::Result<Connection> {
    Connection::open(folder(here).join("v1.sqlite3"))
}

/// One more resource, as another one is but for what `change` does.
fn adds(
    store: &Connection,
    like: &str,
    n: u8,
    change: impl Fn(&mut Value),
) -> Result<String, Box<dyn Error>> {
    let found = "SELECT session, record FROM resources WHERE record LIKE ?1";
    let (session, text): (Vec<u8>, String) =
        store.query_row(found, [format!("{{\"key\":\"{like}%")], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
    let key = ResourceKey::from_bytes([n; 16]);
    let mut record: Value = serde_json::from_str(&text)?;
    record["key"] = json!(key.to_string());
    change(&mut record);
    store.execute(
        "INSERT INTO resources VALUES (?1, ?2, ?3, NULL, 1, ?4)",
        params![
            key.as_bytes(),
            session,
            record["kind"].as_str(),
            record.to_string()
        ],
    )?;
    let members = "SELECT record FROM sessions WHERE key = ?1";
    let owner: String = store.query_row(members, [&session], |row| row.get(0))?;
    let mut owner: Value = serde_json::from_str(&owner)?;
    if let Some(all) = owner["members"].as_array_mut() {
        all.push(json!(key.to_string()));
    }
    store.execute(
        "UPDATE sessions SET record = ?2 WHERE key = ?1",
        params![session, owner.to_string()],
    )?;
    Ok(key.to_string())
}

/// A terminal of `日本語` in [`STABLE`] that an app's tree is bound to.
const PARENT: &str = "spza65nq65ijhus6kbdiwqfvwq";
const TREE: &str = "ebufj5bbadzqfy5jjq6juwydti";

/// What can't come along, and what 2.0 wants otherwise.
fn odd_things(here: &Computer) -> Tested {
    let store = store_of(here)?;
    // The picture of the app whose tree is there: one app.
    adds(&store, TREE, 1, |row| {
        row["kind"] = json!("pixel_surface");
    })?;
    adds(&store, TREE, 2, |row| {
        row["kind"] = json!("document");
        row["launch"] = Value::Null;
    })?;
    adds(&store, TREE, 3, |row| {
        row["kind"] = json!("hologram");
        row["launch"] = json!({ "light": 7 });
    })?;
    adds(&store, TREE, 4, |row| {
        row["kind"] = json!("agent_session");
        row["launch"] = json!({ "agent": { "provider": "claude", "native_id": "abc" } });
    })?;
    // A number twice, and a run that ended.
    adds(&store, PARENT, 5, |row| {
        row["name"] = json!("zwei\u{7}mal");
        row["activation"]["state"] = json!("completed");
        row["activation"]["ended"] = json!(1_798_291_354_999_u64);
        row["activation"]["outcome"] = json!({ "exit": { "status": 3 } });
    })?;
    adds(&store, PARENT, 6, |row| {
        row["activation"] = Value::Null;
        row["on_exit"] = json!("retain");
        row["launch"]["terminal"]["pane_id"] = json!(4_000_000_000_u32);
    })?;
    // Nothing is in it, and it was not to last.
    let empty = SessionKey::from_bytes([7; 16]);
    let row = json!({
        "key": empty.to_string(), "name": "kurz", "lifetime": "ephemeral", "members": [],
        "awaiting_organization": false, "arrangement": null, "created": 5, "revision": 1,
        "attrs": { "project": null, "directory": null, "host_label": null, "repository": null },
        "recent": null,
    });
    store.execute(
        "INSERT INTO sessions VALUES (?1, 'kurz', 'ephemeral', 0, 1, ?2)",
        params![empty.as_bytes(), row.to_string()],
    )?;
    // What a command would read as a tab of `arbeit`.
    store.execute(
        "UPDATE sessions SET name = 'arbeit:1', record = replace(record, '\"leer\"', '\"arbeit:1\"') \
         WHERE name = 'leer'",
        [],
    )?;
    Ok(())
}

#[test]
fn every_block_is_as_rust_makes_it() -> Tested {
    for (what, parts, is_odd) in [
        ("stable", STABLE, false),
        ("blood", BLOOD, false),
        ("odd", STABLE, true),
    ] {
        let here = left_by(parts)?;
        if is_odd {
            odd_things(&here)?;
        }
        let expected = rust_makes(&here)?;
        assert!(expected.along.panes > 8, "{what}");
        assert!(expected.along.others >= if is_odd { 3 } else { 1 }, "{what}");
        begins_with_the_same(&here, &expected)?;

        // A start that was cut short before it had a store, or while it made
        // it: the next one begins with the same.
        for cut in [None, Some(0)] {
            let store = new_store(&here)?;
            let dir = store.parent().ok_or("no folder")?;
            for entry in fs::read_dir(dir)? {
                let path = entry?.path();
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                if path.is_file() && name.starts_with("v2.sqlite3") {
                    fs::remove_file(path)?;
                }
            }
            if let Some(len) = cut {
                fs::File::create(&store)?.set_len(len)?;
            }
            begins_with_the_same(&here, &expected)?;
        }
    }
    Ok(())
}

/// Whether `SQLite` made its index there.
fn has_index(here: &Computer) -> bool {
    folder(here).join("v1.sqlite3-shm").exists()
}

/// What a 1.x server wrote last is only in the file beside its store when it
/// crashes, and nothing but that file says so.
#[test]
fn what_a_crash_left_in_the_second_file_comes_along() -> Tested {
    let here = left_by(STABLE)?;
    let ran = tempfile::tempdir()?;
    let live = ran.path().join("v1.sqlite3");
    fs::rename(folder(&here).join("v1.sqlite3"), &live)?;
    let store = Connection::open(&live)?;
    store.pragma_update(None, "journal_mode", "WAL")?;
    store.execute(
        "UPDATE sessions SET name = 'zuletzt', record = replace(record, '\"leer\"', '\"zuletzt\"') \
         WHERE name = 'leer'",
        [],
    )?;
    for part in ["", "-wal"] {
        let name = format!("v1.sqlite3{part}");
        fs::copy(ran.path().join(&name), folder(&here).join(&name))?;
    }
    drop(store);
    assert!(fs::metadata(folder(&here).join("v1.sqlite3-wal"))?.size() > 0);

    let looked = here.phux(&["preview-upgrade", "--json"])?;
    assert!(matches!(looked.code, Some(0 | 10)), "{looked:?}");
    let expected = rust_makes(&here)?;
    let named = |name: &str| expected.seed.rows.sessions.iter().any(|s| s.name == name);
    assert!(named("zuletzt") && !named("leer"));
    begins_with_the_same(&here, &expected)?;
    assert!(!has_index(&here));
    Ok(())
}

/// Each commit adds a session with one terminal, and every few of them the
/// second file is folded into the store.
fn writes(path: &Path, ends: &AtomicBool) -> Result<(u32, Duration), Box<dyn Error + Send + Sync>> {
    let mut store = Connection::open(path)?;
    // Held up even once, a commit fails.
    store.busy_timeout(Duration::ZERO)?;
    let (mut n, mut slowest) = (0u32, Duration::ZERO);
    while !ends.load(Ordering::Relaxed) {
        n += 1;
        let begun = Instant::now();
        let mut key = [9u8; 16];
        key[..4].copy_from_slice(&n.to_be_bytes());
        let (session, block) = (SessionKey::from_bytes(key), ResourceKey::from_bytes(key));
        let (session_key, block_key) = (session.to_string(), block.to_string());
        let row = json!({
            "key": session_key, "name": format!("s{n}"), "lifetime": "persistent",
            "members": [block_key], "awaiting_organization": false, "arrangement": null,
            "created": 5, "revision": 1, "recent": null,
            "attrs": { "project": null, "directory": null, "host_label": null, "repository": null },
        });
        let operation = ResourceKey::from_bytes(key).to_string();
        let pane = json!({
            "key": block_key, "session": session_key, "name": null, "kind": "terminal",
            "provenance": {
                "created_by": { "principal": "owner", "client": null, "on_behalf_of": null },
                "operation": operation, "parent": null,
            },
            "launch": { "terminal": { "argv": [], "env": [], "pane_id": 100 + n } },
            "on_exit": "remove", "durable_result": false, "activation": null, "revision": 1,
        });
        let commit = store.transaction()?;
        commit.execute(
            "INSERT INTO sessions VALUES (?1, ?2, 'persistent', 0, 1, ?3)",
            params![key, format!("s{n}"), row.to_string()],
        )?;
        commit.execute(
            "INSERT INTO resources VALUES (?1, ?1, 'terminal', NULL, 1, ?2)",
            params![key, pane.to_string()],
        )?;
        commit.commit()?;
        slowest = slowest.max(begun.elapsed());
        if n.is_multiple_of(5) {
            store.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()))?;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok((n, slowest))
}

/// A 1.x server that works meanwhile: each copy is of one moment, and nothing
/// that it writes has to wait.
#[test]
fn a_server_that_writes_is_not_held_up() -> Tested {
    let here = left_by(STABLE)?;
    let path = folder(&here).join("v1.sqlite3");
    let store = store_of(&here)?;
    store.pragma_update(None, "journal_mode", "WAL")?;
    let lock = fs::File::open(folder(&here).join("v1.sqlite3.lock"))?;
    lock.try_lock()?;
    let ends = AtomicBool::new(false);
    let (mut seen, wrote) = std::thread::scope(|scope| {
        let writer = scope.spawn(|| writes(&path, &ends));
        let looked: Vec<_> = (0..12)
            .map(|_| here.phux(&["preview-upgrade", "--json"]).map_err(|why| why.to_string()))
            .collect();
        ends.store(true, Ordering::Relaxed);
        (looked, writer.join())
    });
    let (commits, _slowest) = wrote.map_err(|_| "the writer fell")?.map_err(|why| why.to_string())?;
    assert!(commits > 5, "{commits}");
    let mut counts = Vec::new();
    for said in seen.drain(..) {
        let said = said?;
        assert!(matches!(said.code, Some(0 | 10)), "{said:?}");
        let json: Value = serde_json::from_str(&said.out)?;
        assert_eq!(json["server"], "running");
        let before = &json["report"]["before"];
        let count = |of: &str| before[of].as_u64().ok_or("no count");
        // Both of one commit, or none.
        counts.push((count("sessions")?, count("blocks")?));
    }
    let apart: Vec<_> = counts.iter().map(|(s, b)| b.abs_diff(*s)).collect();
    assert!(apart.windows(2).all(|two| two[0] == two[1]), "{counts:?}");
    assert!(counts.is_sorted() && counts.first() < counts.last(), "{counts:?}");
    drop(lock);
    Ok(())
}
