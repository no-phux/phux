//! What the server under test made of a 1.x store, next to what
//! the phux that is out makes of it: every session, tab and block.

use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use phux_core::{ResourceKey, SessionKey};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, params};

use super::*;
use crate::way_back::copies;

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

/// Each row, by its table.
type Tables = BTreeMap<&'static str, Vec<Vec<Value>>>;

/// What a server made of a 1.x store.
struct Made {
    /// What it says of it.
    along: Value,
    rows: Tables,
}

/// What is there after a start, without what that start changes: a shell begins,
/// and its block and session count that.
const ROWS: [(&str, &str); 5] = [
    (
        "meta",
        "SELECT k, v FROM meta WHERE k IN ('host', 'intake', 'next_alias') ORDER BY k",
    ),
    (
        "sessions",
        "SELECT key, name, record FROM sessions ORDER BY key",
    ),
    (
        "tabs",
        "SELECT key, session, revision, record FROM tabs ORDER BY key",
    ),
    (
        "blocks",
        "SELECT key, alias, session, creator, flavor, record FROM blocks ORDER BY key",
    ),
    (
        "payloads",
        "SELECT block, options_format, options FROM payloads ORDER BY block",
    ),
];

/// JSON may have its fields in another order.
fn value(of: ValueRef<'_>) -> Value {
    match of {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(n) => json!(n),
        ValueRef::Real(n) => json!(n),
        ValueRef::Text(bytes) | ValueRef::Blob(bytes) => {
            let mut read = serde_json::from_slice(bytes).unwrap_or_else(|_| json!(bytes));
            if let Some(fields) = read.as_object_mut() {
                for counts in ["run", "revision", "view"] {
                    fields.remove(counts);
                }
            }
            read
        }
    }
}

fn rows(store: &Path) -> Result<Tables, Box<dyn Error>> {
    let store = Connection::open_with_flags(store, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut all = BTreeMap::new();
    for (table, asks) in ROWS {
        let mut asks = store.prepare(asks)?;
        let columns = asks.column_count();
        let found = asks.query_map([], |row| {
            (0..columns).map(|n| Ok(value(row.get_ref(n)?))).collect()
        })?;
        all.insert(table, found.collect::<Result<_, _>>()?);
    }
    Ok(all)
}

/// Starts the server for the first time, and ends it.
fn begins(here: &Computer) -> Result<Made, Box<dyn Error>> {
    here.does(&["server", "--ensure", "--no-seed"])?;
    let along = came(here)?;
    here.does(&["server", "stop", "--yes"])?;
    let rows = rows(&new_store(here)?)?;
    Ok(Made { along, rows })
}

/// It has the same as the other one.
fn begins_with_the_same(here: &Computer, expected: &Made) -> Tested {
    let before = all_of_1x(here)?;
    let made = begins(here)?;
    assert_eq!(all_of_1x(here)?, before);
    assert_eq!(made.along, expected.along);
    for (table, _) in ROWS {
        let (ours, theirs) = (&made.rows[table], &expected.rows[table]);
        assert_eq!(ours.len(), theirs.len(), "{table}");
        for (ours, theirs) in ours.iter().zip(theirs) {
            assert_eq!(ours, theirs, "{table}");
        }
    }
    Ok(())
}

/// What the phux that is out makes of it on this computer, where nothing of that
/// stays.
fn released_makes(here: &mut Computer, released: &Path) -> Result<Made, Box<dyn Error>> {
    let before = all_of_1x(here)?;
    let judged = std::mem::replace(&mut here.program, here.home.path().join("released/phux"));
    copies(released, &here.program)?;
    here.profile = Some("dev");
    let made = begins(here)?;
    (here.program, here.profile) = (judged, None);
    assert_eq!(all_of_1x(here)?, before);
    let store = new_store(here)?;
    fs::remove_dir_all(store.parent().ok_or("no folder")?)?;
    Ok(made)
}

fn released() -> Option<PathBuf> {
    std::env::var_os("PHUX_TEST_RELEASED").map(PathBuf::from)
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
    // What a command would read as a tab of `arbeit`.
    store.execute(
        "UPDATE sessions SET name = 'arbeit:1', record = replace(record, '\"leer\"', '\"arbeit:1\"') \
         WHERE name = 'leer'",
        [],
    )?;
    Ok(())
}

#[test]
fn every_block_is_as_the_released_one_makes_it() -> Tested {
    let Some(released) = released() else {
        return Ok(());
    };
    for (what, parts, is_odd) in [
        ("stable", STABLE, false),
        ("blood", BLOOD, false),
        ("odd", STABLE, true),
    ] {
        let mut here = left_by(parts)?;
        if is_odd {
            odd_things(&here)?;
        }
        let expected = released_makes(&mut here, &released)?;
        let along = &expected.along;
        assert!(along["panes"].as_u64() > Some(8), "{what}: {along}");
        let others = along["left"]["others"].as_u64();
        assert!(
            others >= Some(if is_odd { 3 } else { 1 }),
            "{what}: {along}"
        );
        begins_with_the_same(&here, &expected)?;

        // A start that was cut short before it had a store, or while it made
        // it: the next one begins with the same.
        for cut in [None, Some(0)] {
            let store = new_store(&here)?;
            let dir = store.parent().ok_or("no folder")?;
            // By then it has written down what comes, and nothing else.
            let words = dir.join("came-along.json");
            let came = fs::read(&words)?;
            fs::remove_dir_all(dir)?;
            fs::DirBuilder::new().mode(0o700).create(dir)?;
            fs::write(words, came)?;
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
    let Some(released) = released() else {
        return Ok(());
    };
    let mut here = left_by(STABLE)?;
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
    let expected = released_makes(&mut here, &released)?;
    let named = |name: &str| {
        let text = json!(name.as_bytes());
        expected.rows["sessions"].iter().any(|row| row[1] == text)
    };
    assert!(named("zuletzt") && !named("leer"));
    begins_with_the_same(&here, &expected)?;
    assert!(!has_index(&here));
    Ok(())
}

/// Each commit adds a session with one terminal, and every few of them the
/// second file is folded into the store. It goes on until nobody holds the
/// other end of `ends`.
fn writes(path: &Path, ends: &Receiver<()>) -> Result<u32, Box<dyn Error + Send + Sync>> {
    let mut store = Connection::open(path)?;
    // Held up even once, a commit fails.
    store.busy_timeout(Duration::ZERO)?;
    let mut n = 0u32;
    while ends.recv_timeout(Duration::from_millis(20)) == Err(RecvTimeoutError::Timeout) {
        n += 1;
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
        if n.is_multiple_of(5) {
            store.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()))?;
        }
    }
    Ok(n)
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
    let (goes_on, ends) = mpsc::channel();
    let (seen, wrote) = std::thread::scope(|scope| {
        let writer = scope.spawn(move || writes(&path, &ends));
        let looked: Vec<_> = (0..12)
            .map(|_| {
                here.phux(&["preview-upgrade", "--json"])
                    .map_err(|why| why.to_string())
            })
            .collect();
        drop(goes_on);
        (looked, writer.join())
    });
    let commits = wrote
        .map_err(|_| "the writer fell")?
        .map_err(|why| why.to_string())?;
    assert!(commits > 5, "{commits}");
    let mut counts = Vec::new();
    for said in seen {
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
    assert!(
        counts.is_sorted() && counts.first() < counts.last(),
        "{counts:?}"
    );
    drop(lock);
    Ok(())
}
