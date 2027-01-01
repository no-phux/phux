//! What a newer build wrote survives an older one.

use std::collections::BTreeMap;

use phux_core::OperationId;
use phux_core::SessionLifetime;
use phux_core::Stamp;
use phux_core::block::CreatorName;
use phux_core::block::Op;
use phux_core::block::Side;
use phux_core::block::read_row;
use phux_server::org_store::v2::Beside;
use phux_server::org_store::v2::Store;
use serde_json::Value;
use serde_json::json;

use crate::host::Host;
use crate::host::beside;
use crate::host::new_tab;
use crate::host::owner;
use crate::server::Server;
use crate::server::plain;
use crate::support::raw;
use crate::support::reseal;

/// Add an unknown field to every object at any depth but maps with keys of
/// their own, and return how many.
fn mark(value: &mut Value, next: &mut u64) {
    match value {
        Value::Object(fields) => {
            fields.values_mut().for_each(|value| mark(value, next));
            // An object of one field is a choice, not a record.
            if fields.len() > 1 {
                *next += 1;
                fields.insert("later".to_owned(), json!({"n": *next, "é": [null, 1.5]}));
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|value| mark(value, next)),
        _ => {}
    }
}

pub fn record(path: &std::path::Path, table: &str, key: &[u8]) -> Value {
    let text: String = raw(path)
        .query_row(
            &format!("SELECT record FROM {table} WHERE key = ?1"),
            [key],
            |row| row.get(0),
        )
        .unwrap();
    read_row(&text).unwrap()
}

/// What a newer build does to one row each of three tables: it adds a column,
/// fields, a creator nobody has heard of, and a role.
pub fn write_as_newer<'t>(
    path: &std::path::Path,
    keys: [(&'t str, &[u8; 16]); 3],
) -> BTreeMap<&'t str, Value> {
    let db = raw(path);
    let mut wrote = BTreeMap::new();
    for (table, key) in keys {
        let mut value = record(path, table, key);
        mark(&mut value, &mut 0);
        if table == "blocks" {
            value["made_by"]["creator"] = json!("future.creator");
            value["made_by"]["flavor"] = json!("odd");
            value["acts_for"] = json!({"a_new_role": {"deep": [1, 2]}});
        }
        db.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN later BLOB"))
            .unwrap();
        db.execute(
            &format!("UPDATE {table} SET record = ?1, later = x'00ff' WHERE key = ?2"),
            rusqlite::params![value.to_string(), key.as_slice()],
        )
        .unwrap();
        wrote.insert(table, value);
    }
    db.execute(
        "UPDATE blocks SET creator = 'future.creator', flavor = 'odd' WHERE key = ?1",
        [keys[2].1.as_slice()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO creators VALUES ('future.creator', 3, 4, NULL, x'')",
        [],
    )
    .unwrap();
    for table in ["sessions", "tabs", "blocks", "creators"] {
        reseal(&db, table);
    }
    wrote
}

#[test]
fn what_a_newer_build_wrote_survives_a_change_by_this_one() {
    let mut server = Server::new();
    let work = server.session("work", SessionLifetime::Persistent);
    let a = server.block(plain(), new_tab(work));
    server.block(plain(), beside(a, Side::Right));
    let tab = server.host.tab(a);
    let path = server.path();
    let (_dir, _, now) = server.stop();

    let keys = [
        ("sessions", work.as_bytes()),
        ("tabs", tab.as_bytes()),
        ("blocks", a.as_bytes()),
    ];
    let mut wrote = write_as_newer(&path, keys);
    let opened = Store::open(&path, now).unwrap();
    assert!(!opened.mended, "{:?}", opened.store.set_aside());
    let mut host = Host::new();
    host.model = opened.model;
    host.now = now.0 + 1;
    let mut store = opened.store;
    let mut seq = opened.journal_seq;
    for op in [
        Op::SessionRename {
            session: work,
            name: "renamed".to_owned(),
        },
        Op::TabRename {
            tab,
            name: Some("renamed".to_owned()),
        },
        Op::BlockRename {
            block: a,
            name: Some("renamed".to_owned()),
            apart: None,
        },
    ] {
        seq += 1;
        // Past core's test host, which numbers from the start again.
        let operation = OperationId::from_bytes([u8::try_from(host.now % 251).unwrap(); 16]);
        let applied = host
            .send(&owner(), &phux_core::block::Command { operation, op })
            .unwrap();
        store
            .commit(
                &applied.transition,
                &Beside::default(),
                seq,
                Stamp(host.now),
            )
            .unwrap();
    }
    drop(store);
    for (table, key) in keys {
        let mut expected = wrote.remove(table).unwrap();
        let now = record(&path, table, key);
        assert_eq!(now["name"], json!("renamed"));
        for changed in ["name", "revision", "view"] {
            if expected.get(changed).is_some() {
                expected[changed] = now[changed].clone();
            }
        }
        if table == "blocks" {
            expected["chosen"]["name"] = json!(true);
        }
        assert_eq!(now, expected, "{table}");
        let later: Vec<u8> = raw(&path)
            .query_row(
                &format!("SELECT later FROM {table} WHERE key = ?1"),
                [key.as_slice()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(later, [0, 0xff], "{table}");
    }
    let creator: CreatorName = "future.creator".parse().unwrap();
    let opened = Store::open(&path, now).unwrap();
    assert!(!opened.mended, "{:?}", opened.unseen);
    let store = opened.store;
    let seen = store.creator(&creator).unwrap().unwrap();
    assert_eq!((seen.generation.0, seen.declaration), (3, None));
}
