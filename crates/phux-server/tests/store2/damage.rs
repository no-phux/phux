//! A damaged row is kept, reported, and in nobody's way.

use phux_core::block::{BlockKey, Model, Reach, RunState};
use phux_server::org_store::v2::{Opened, Store};
use rusqlite::types::Value;

use crate::server::busy;
use crate::support::{crashed, raw, reseal};

const TABLES: [&str; 7] = [
    "sessions",
    "tabs",
    "blocks",
    "closes",
    "owed",
    "stops",
    "externals",
];

fn records(path: &std::path::Path, table: &str) -> Vec<(i64, String)> {
    let db = raw(path);
    let mut all = db
        .prepare(&format!("SELECT rowid, record FROM {table}"))
        .unwrap();
    let rows = all
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap();
    rows.collect::<Result<_, _>>().unwrap()
}

/// Open twice: the second time there is nothing left to do.
fn settles(path: &std::path::Path, what: &str) -> Opened {
    let now = phux_core::Stamp(5_000);
    let first = Store::open(path, now).unwrap_or_else(|error| panic!("{what}: {error}"));
    let (model, mended) = (first.model, first.mended);
    drop(first.store);
    let second = Store::open(path, now).unwrap();
    assert!(!second.mended, "{what}: {:?}", second.store.set_aside());
    assert_eq!(second.model, model, "{what}");
    Opened { mended, ..second }
}

/// Records of `is` that are as they were in `was`.
fn same(was: &Model, is: &Model) -> usize {
    let (was, is) = (was.clone().into_rows(), is.clone().into_rows());
    was.sessions
        .iter()
        .filter(|row| is.sessions.contains(row))
        .count()
        + was.tabs.iter().filter(|row| is.tabs.contains(row)).count()
        + was
            .blocks
            .iter()
            .filter(|row| is.blocks.contains(row))
            .count()
        + was
            .closes
            .iter()
            .filter(|row| is.closes.contains(row))
            .count()
        + was.owed.iter().filter(|row| is.owed.contains(row)).count()
        + was
            .stops
            .iter()
            .filter(|row| is.stops.contains(row))
            .count()
        + was
            .externals
            .iter()
            .filter(|row| is.externals.contains(row))
            .count()
}

#[test]
fn any_one_row_may_be_damaged_in_any_way() {
    let server = busy();
    let model = server.host.model.clone();
    let most = same(&model, &model);
    let dir = tempfile::tempdir().unwrap();
    let mut damaged = 0;
    for table in TABLES {
        let rows = records(&crashed(&server.path(), dir.path()), table);
        assert!(!rows.is_empty(), "{table} has no row to damage");
        for (rowid, text) in rows {
            let middle = text.len() / 2;
            let twice = text.replacen('{', "{\"extra key\":1,\"extra key\":2,", 1);
            for (how, value) in [
                ("cut", Value::Text(text[..middle].to_owned())),
                ("empty", Value::Text(String::new())),
                ("not a record", Value::Text("null".to_owned())),
                ("a key twice", Value::Text(twice)),
                ("bytes", Value::Blob(vec![0xff, 0, 1])),
                ("too deep", Value::Text("[".repeat(100_000))),
            ] {
                let path = crashed(&server.path(), dir.path());
                let db = raw(&path);
                db.execute(
                    &format!("UPDATE {table} SET record = ?1 WHERE rowid = ?2"),
                    rusqlite::params![value, rowid],
                )
                .unwrap();
                drop(db);
                let what = format!("{table} {rowid} {how}");
                let opened = settles(&path, &what);
                assert!(opened.mended, "{what}");
                let aside = opened.store.set_aside().unwrap();
                let bytes = match value {
                    Value::Text(text) => text.into_bytes(),
                    Value::Blob(bytes) => bytes,
                    _ => unreachable!(),
                };
                let kept = aside
                    .iter()
                    .filter(|row| row.table == table && row.record == bytes);
                assert_eq!(kept.count(), 1, "{what}: {aside:?}");
                assert!(aside.iter().all(|row| !row.reason.is_empty()), "{what}");
                // The row itself, what orders or names it, and for a tab
                // the blocks that lost their place.
                let left = same(&model, &opened.model);
                let near = if table == "tabs" { 6 } else { 4 };
                assert!(
                    left + near >= most,
                    "{what}: {left} of {most} left, {aside:#?}"
                );
                let blocks = |model: &Model| model.blocks().map(|b| b.key).collect::<Vec<_>>();
                assert_eq!(blocks(&opened.model), blocks(&model), "{what}");
                assert_eq!(
                    opened.model.sessions().count(),
                    model.sessions().count(),
                    "{what}"
                );
                damaged += 1;
            }
        }
    }
    assert!(damaged >= 80, "{damaged}");
}

#[test]
fn any_one_row_may_be_missing() {
    let server = busy();
    let dir = tempfile::tempdir().unwrap();
    for table in TABLES {
        for (rowid, _) in records(&crashed(&server.path(), dir.path()), table) {
            let path = crashed(&server.path(), dir.path());
            raw(&path)
                .execute(&format!("DELETE FROM {table} WHERE rowid = ?1"), [rowid])
                .unwrap();
            settles(&path, &format!("{table} {rowid} gone"));
        }
    }
}

#[test]
fn several_damaged_rows_at_once() {
    let server = busy();
    let dir = tempfile::tempdir().unwrap();
    // Every row of one table, then every row of all.
    for tables in TABLES.iter().map(std::slice::from_ref).chain([&TABLES[..]]) {
        let path = crashed(&server.path(), dir.path());
        let mut damaged = 0;
        for table in tables {
            damaged += records(&path, table).len();
            raw(&path)
                .execute(&format!("UPDATE {table} SET record = '{{'"), [])
                .unwrap();
        }
        let opened = settles(&path, &format!("{tables:?}"));
        let aside = opened.store.set_aside().unwrap();
        assert_eq!(
            aside.iter().filter(|row| row.record == b"{").count(),
            damaged
        );
        let blocks = |model: &Model| model.blocks().map(|b| (b.key, b.alias)).collect::<Vec<_>>();
        assert_eq!(
            blocks(&opened.model),
            blocks(&server.host.model),
            "{tables:?}"
        );
    }
}

#[test]
fn a_damaged_block_keeps_its_place_its_number_and_its_bytes() {
    let server = busy();
    let was = server.host.model.clone();
    let dir = tempfile::tempdir().unwrap();
    let path = crashed(&server.path(), dir.path());
    raw(&path)
        .execute("UPDATE blocks SET record = '{'", [])
        .unwrap();
    let opened = settles(&path, "blocks");
    for block in was.blocks() {
        let now = opened.model.block(block.key).unwrap();
        assert_eq!((now.alias, now.session), (block.alias, block.session));
        assert_eq!(now.made_by.creator, block.made_by.creator);
        assert_eq!(opened.model.tab_of(block.key), was.tab_of(block.key));
        assert_eq!(now.external, block.external);
        let payload = |store: &Store, key: BlockKey| store.payload(key).unwrap();
        assert_eq!(
            payload(&opened.store, block.key),
            payload(&server.store, block.key)
        );
        // Nobody may say that what it ran is over.
        let run = now.run.as_ref().unwrap();
        assert_eq!(run.state, RunState::Lost);
        assert!(run.id > block.run.as_ref().unwrap().id);
    }
}

#[test]
fn a_row_that_disagrees_with_its_columns_is_damaged() {
    let server = busy();
    let dir = tempfile::tempdir().unwrap();
    for (change, column) in [
        (
            "UPDATE sessions SET revision = revision + 1 WHERE name = 'work'",
            "revision",
        ),
        (
            "UPDATE sessions SET name = 'other' WHERE name = 'work'",
            "name",
        ),
        (
            "UPDATE blocks SET run_state = 'odd' WHERE rowid = 1",
            "run_state",
        ),
        ("UPDATE blocks SET alias = 900 WHERE rowid = 1", "alias"),
        (
            "UPDATE externals SET block = zeroblob(16) WHERE rowid = 1",
            "block",
        ),
        ("UPDATE tabs SET key = zeroblob(16) WHERE rowid = 1", "key"),
    ] {
        let path = crashed(&server.path(), dir.path());
        let changed = raw(&path).execute(change, []).unwrap();
        assert_eq!(changed, 1, "{change}");
        let opened = settles(&path, change);
        let aside = opened.store.set_aside().unwrap();
        assert_eq!(opened.model, server.host.model, "{change}");
        let named = aside
            .iter()
            .any(|row| row.reason.contains(&format!("its {column} column")));
        assert!(named, "{change}: {aside:?}");
    }
}

/// Every row reads, and together they break a rule.
#[test]
fn a_broken_rule_is_mended_and_what_was_there_is_kept() {
    let server = busy();
    let dir = tempfile::tempdir().unwrap();
    let record = |path: &std::path::Path, sql: &str| -> (i64, serde_json::Value) {
        let row = raw(path).query_row(sql, [], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)));
        let (rowid, text) = row.unwrap();
        (rowid, serde_json::from_str(&text).unwrap())
    };
    let block =
        "SELECT rowid, record FROM blocks WHERE json_extract(record, '$.bound_to') IS NOT NULL";
    let missing = serde_json::json!(BlockKey::from_bytes([9; 16]));
    for (sql, field, value) in [
        (block, "bound_to", missing.clone()),
        (block, "detached", serde_json::Value::Null),
        (block, "borrowed", serde_json::json!(true)),
        (block, "name", serde_json::json!("")),
        (
            "SELECT rowid, record FROM tabs",
            "name",
            serde_json::json!(""),
        ),
        (
            "SELECT rowid, record FROM closes",
            "target",
            serde_json::json!({"block": missing}),
        ),
        (
            "SELECT rowid, record FROM sessions WHERE name = 'work'",
            "tabs",
            serde_json::json!([]),
        ),
    ] {
        let path = crashed(&server.path(), dir.path());
        let table = sql.split_whitespace().nth(4).unwrap();
        let (rowid, mut value_of) = record(&path, sql);
        value_of[field] = value;
        let text = value_of.to_string();
        raw(&path)
            .execute(
                &format!("UPDATE {table} SET record = ?1 WHERE rowid = ?2"),
                rusqlite::params![text, rowid],
            )
            .unwrap();
        reseal(&raw(&path), table);
        let what = format!("{table} {field}");
        let opened = settles(&path, &what);
        assert!(opened.mended, "{what}");
        let aside = opened.store.set_aside().unwrap();
        // Of one that only another row could mend, that row is kept.
        assert!(
            !aside.is_empty() && aside.iter().all(|row| !row.reason.is_empty()),
            "{what}"
        );
        if table != "tabs" || field == "name" {
            assert!(
                aside.iter().any(|row| row.record == text.as_bytes()),
                "{what}: {aside:?}"
            );
        }
        let blocks = opened.model.blocks().count();
        assert_eq!(blocks, server.host.model.blocks().count(), "{what}");
        // Only what broke the rule changed.
        assert!(
            same(&server.host.model, &opened.model) + 2
                >= same(&server.host.model, &server.host.model),
            "{what}"
        );
    }
}

/// It still parses, and is not what was stored.
#[test]
fn a_damaged_text_that_still_reads_is_not_believed() {
    let server = busy();
    let dir = tempfile::tempdir().unwrap();
    let model = &server.host.model;
    let block = model.blocks().find(|block| block.name.is_none()).unwrap();
    for (from, to) in [
        ("\"reach\":\"granted\"", "\"reach\":\"owner_only\""),
        ("\"name\":null", "\"name\":\"x\""),
        // The field takes its default, and its value looks like news.
        ("\"bound_to\"", "\"bound_tp\""),
        ("\"on_end\"", "\"on_enc\""),
    ] {
        let path = crashed(&server.path(), dir.path());
        let sql = "UPDATE blocks SET record = replace(record, ?1, ?2)
                   WHERE key = ?3 AND instr(record, ?1) > 0";
        let key = block.key.as_bytes().as_slice();
        let changed = raw(&path).execute(sql, rusqlite::params![from, to, key]);
        assert_eq!(changed.unwrap(), 1, "{from}");
        let opened = settles(&path, from);
        assert!(opened.mended, "{from}");
        let aside = opened.store.set_aside().unwrap();
        let kept = aside
            .iter()
            .any(|row| String::from_utf8_lossy(&row.record).contains(to));
        assert!(kept, "{from}: {aside:?}");
        let now = opened.model.block(block.key).unwrap();
        assert_eq!((now.name.as_deref(), now.alias), (None, block.alias));
        assert_eq!(now.run.as_ref().unwrap().state, RunState::Lost, "{from}");
    }
}

/// Nobody knows any more what a person chose for it, so nothing is risked.
#[test]
fn a_damaged_id_stays_private_and_known() {
    let server = busy();
    let dir = tempfile::tempdir().unwrap();
    let path = crashed(&server.path(), dir.path());
    let change = "UPDATE externals SET record = '' WHERE external = 'talk 2'";
    assert_eq!(raw(&path).execute(change, []).unwrap(), 1);
    let rows = settles(&path, change).model.into_rows();
    let row = rows
        .externals
        .iter()
        .find(|row| row.id.as_str() == "talk 2");
    let row = row.unwrap();
    assert_eq!(row.reach, Some(Reach::OwnerOnly));
    assert!(row.given && row.left.is_none() && row.closed.is_some());
}

/// An id marked as gone whose block is here is only marked wrongly.
#[test]
fn an_id_wrongly_marked_as_gone_keeps_everything_else() {
    let server = busy();
    let dir = tempfile::tempdir().unwrap();
    let path = crashed(&server.path(), dir.path());
    let before = server.host.model.clone().into_rows();
    let here = before.externals.iter().find(|row| row.left.is_none());
    let here = here.unwrap().clone();
    let mut wrong = here.clone();
    wrong.left = Some(phux_core::Stamp(1));
    let text = phux_core::block::write_row(&wrong).unwrap();
    let change = "UPDATE externals SET record = ?1 WHERE external = ?2";
    let done = raw(&path).execute(change, [&text, here.id.as_str()]);
    assert_eq!(done.unwrap(), 1);
    reseal(&raw(&path), "externals");
    let opened = settles(&path, change);
    assert!(opened.mended);
    assert_eq!(opened.model, server.host.model);
}
