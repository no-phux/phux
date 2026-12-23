//! Damage that gives two rows one key or number.

use std::path::Path;

use phux_server::org_store::v2::Store;
use rusqlite::config::DbConfig;

use crate::server::{busy_and, plain};
use crate::support::{copy, end, raw, stays_mended, work};

/// One flipped bit gives a row another one's key or number. The checksum says
/// which of the two it was.
#[test]
fn a_flipped_bit_that_repeats_a_number_is_put_right() {
    let mut server = busy_and(false);
    let session = work(&server.host.model);
    for _ in 0..12 {
        server.block(plain(), crate::host::new_tab(session));
    }
    let (_dir, path) = copy(&server.path());
    let count =
        |path: &Path, sql: &str| -> i64 { raw(path).query_row(sql, [], |row| row.get(0)).unwrap() };
    let model = &server.host.model;
    raw(&path)
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
        .unwrap();
    let clean = std::fs::read(&path).unwrap();
    let all: Vec<_> = model
        .blocks()
        .map(|block| {
            (
                block.key,
                u8::try_from(block.alias.0).unwrap(),
                block.session,
            )
        })
        .collect();
    let mut tried = 0;
    for (key, alias, session) in &all {
        for bit in 0..7 {
            let other = alias ^ (1 << bit);
            if !all.iter().any(|(_, taken, _)| *taken == other) {
                continue;
            }
            let row = [&key.as_bytes()[..], &[*alias], session.as_bytes()].concat();
            // Also where an earlier page left the same bytes behind.
            let found = clean.windows(row.len()).enumerate();
            let found: Vec<_> = found.filter(|(_, bytes)| *bytes == row).collect();
            // SQLite stores a 1 without a byte.
            if found.is_empty() {
                continue;
            }
            std::fs::write(&path, &clean).unwrap();
            for end_of in ["-wal", "-shm"] {
                drop(std::fs::remove_file(end(&path, end_of)));
            }
            let mut bytes = clean.clone();
            for (at, _) in found {
                bytes[at + 16] = other;
            }
            std::fs::write(&path, bytes).unwrap();
            let opened = Store::open(&path, server.now()).unwrap();
            assert_eq!(opened.model, *model, "{alias} as {other}");
            let row = opened.unseen.iter().find(|row| row.table == "blocks");
            assert!(row.is_some(), "{alias} as {other}: {:?}", opened.unseen);
            assert!(row.unwrap().reason.contains("its alias column"));
            assert!(!stays_mended(opened, &path, server.now()));
            tried += 1;
        }
    }
    assert!(tried > 5, "{tried}");
    assert_eq!(
        count(
            &path,
            "SELECT COUNT(*) FROM pragma_integrity_check WHERE integrity_check != 'ok'"
        ),
        0
    );
}

/// Of the tables whose rows prove nothing, the damaged one goes and is kept.
#[test]
fn a_repeated_key_never_refuses_the_store() {
    let server = busy_and(false);
    for (table, column) in [
        ("sessions", "key"),
        ("sessions", "name"),
        ("tabs", "key"),
        ("blocks", "key"),
        ("closes", "close"),
        ("receipts", "operation"),
        ("runs", "run"),
        ("registrations", "generation"),
        ("creators", "name"),
        ("tombstones", "key"),
        ("payloads", "block"),
    ] {
        let (_dir, path) = copy(&server.path());
        let db = raw(&path);
        db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, false)
            .unwrap();
        add_twins(&db, table);
        repeat(&db, table, column);
        drop(db);
        let what = format!("{table}.{column}");
        let opened = Store::open(&path, server.now()).unwrap_or_else(|e| panic!("{what}: {e}"));
        let kept = opened.unseen.iter().filter(|row| row.table == table);
        assert!(kept.count() > 0, "{what}: {:?}", opened.unseen);
        if !["runs", "registrations"].contains(&table) {
            assert_eq!(opened.model, server.host.model, "{what}");
        }
        assert!(!stays_mended(opened, &path, server.now()), "{what}");
    }
}

/// One block's number was damaged and is known. Another, of which only the
/// columns are left, claims that number: it must not get it.
#[test]
fn what_is_proven_comes_before_what_is_not() {
    let mut server = busy_and(false);
    let session = work(&server.host.model);
    let mut keys = [(); 3].map(|()| server.block(plain(), crate::host::new_tab(session)));
    keys.sort();
    let (_dir, path) = copy(&server.path());
    let [known, twin, unknown] = keys.map(|key| hex::encode(key.as_bytes()));
    let was = server.host.model.block(keys[0]).unwrap().alias;
    let db = raw(&path);
    // The one that can't be proven stands first in the table.
    past_the_indexes(
        &db,
        "blocks",
        &[
            format!(
                "UPDATE twin SET alias = {}, record = '{{', rowid = -1 WHERE key = x'{unknown}'",
                was.0
            ),
            format!(
                "UPDATE twin SET alias = (SELECT alias FROM twin WHERE key = x'{twin}') WHERE key = x'{known}'"
            ),
        ],
    );
    drop(db);
    let opened = Store::open(&path, server.now()).unwrap();
    assert_eq!(opened.model.block(keys[0]).unwrap().alias, was);
    assert_eq!(
        opened.model.block(keys[1]),
        server.host.model.block(keys[1])
    );
    assert!(!stays_mended(opened, &path, server.now()));
}

/// Two rows of a table that has fewer.
fn add_twins(db: &rusqlite::Connection, table: &str) {
    let insert = match table {
        "runs" => {
            "INSERT OR IGNORE INTO runs SELECT key, 1 + 100 * t.n, 5000,
                json_set(json_extract(record, '$.run'), '$.id', 1 + 100 * t.n), x'00'
             FROM blocks, (SELECT 1 AS n UNION SELECT 2) t
             WHERE json_extract(record, '$.run') IS NOT NULL
             ORDER BY key, t.n LIMIT 2"
        }
        "registrations" => {
            "INSERT INTO registrations SELECT 'acme.twin', n, zeroblob(32), x'00'
             FROM (SELECT 1 AS n UNION SELECT 3)"
        }
        "tombstones" => {
            "INSERT INTO tombstones SELECT randomblob(16), 5000, x'00'
             FROM (SELECT 1 UNION SELECT 2)"
        }
        _ => return,
    };
    db.execute_batch(insert).unwrap();
    crate::support::reseal(db, table);
}

/// Give one row of `table` the value another has in `column`.
fn repeat(db: &rusqlite::Connection, table: &str, column: &str) {
    let last = |skip| format!("FROM twin ORDER BY rowid DESC LIMIT 1 OFFSET {skip}");
    let change = format!(
        "UPDATE twin SET {column} = (SELECT {column} {}) WHERE rowid = (SELECT rowid {})",
        last(1),
        last(0)
    );
    past_the_indexes(db, table, &[change]);
}

/// Change rows as damage would, without the indexes that forbid it knowing:
/// the changes are made to a copy without any, `twin`, whose pages then take
/// the table's place.
fn past_the_indexes(db: &rusqlite::Connection, table: &str, changes: &[String]) {
    let number = |sql: &str| -> i64 { db.query_row(sql, [], |row| row.get(0)).unwrap() };
    let mut columns = db
        .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
        .unwrap();
    let columns = columns.query_map([], |row| row.get::<_, String>(0));
    let columns: Result<Vec<_>, _> = columns.unwrap().collect();
    db.execute_batch(&format!(
        "CREATE TABLE twin ({}); INSERT INTO twin SELECT * FROM {table}",
        columns.unwrap().join(", ")
    ))
    .unwrap();
    for change in changes {
        assert_eq!(db.execute(change, []).unwrap(), 1, "{change}");
    }
    let root = |name: &str| {
        number(&format!(
            "SELECT rootpage FROM sqlite_schema WHERE name = '{name}'"
        ))
    };
    let (new, old) = (root("twin"), root(table));
    let version = number("PRAGMA schema_version") + 1;
    db.execute_batch(&format!(
        "PRAGMA writable_schema = ON;
         UPDATE sqlite_schema SET rootpage = {new} WHERE type = 'table' AND name = '{table}';
         UPDATE sqlite_schema SET rootpage = {old} WHERE type = 'table' AND name = 'twin';
         PRAGMA schema_version = {version};
         PRAGMA writable_schema = OFF"
    ))
    .unwrap();
    // Another connection, which reads the tables anew.
    raw(Path::new(db.path().unwrap()))
        .execute_batch("DROP TABLE twin")
        .unwrap();
}
