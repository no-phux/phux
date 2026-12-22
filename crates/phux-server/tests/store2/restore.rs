//! Putting a backup back, what a restored store then is, and what an empty
//! log means.

use std::path::Path;

use phux_core::block::{Model, Op};
use phux_server::org_store::v2::{Beside, Error, Store};
use rusqlite::config::DbConfig;

use crate::server::{Server, busy_and, plain};
use crate::support::{copy, end, files, raw, stays_mended, work};

fn mode(path: &Path) -> String {
    raw(path)
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap()
}

/// A backup, and the store it is of after more was done.
fn moved_on() -> (Server, std::path::PathBuf, Model) {
    let mut server = busy_and(false);
    let backup = server.store.snapshot("before").unwrap();
    let was = server.host.model.clone();
    let session = work(&server.host.model);
    for n in 0..5 {
        let name = format!("later {n}");
        server.ok(Op::SessionRename { session, name });
    }
    (server, backup, was)
}

/// A backup is one plain file. The store it becomes must not stay in the mode
/// where one reader from outside stops every commit.
#[test]
fn a_restored_store_commits_beside_a_reader() {
    let (mut server, backup, was) = moved_on();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v2.sqlite3");
    std::fs::copy(&backup, &path).unwrap();
    assert_eq!(mode(&path), "delete");
    let mut opened = Store::open(&path, server.now()).unwrap();
    assert_eq!(opened.model, was);
    assert!(!opened.mended);
    assert_eq!(mode(&path), "wal");
    let reader = raw(&path);
    reader.execute_batch("BEGIN").unwrap();
    let count = "SELECT COUNT(*) FROM blocks";
    let _: i64 = reader.query_row(count, [], |row| row.get(0)).unwrap();
    server.host.model = was;
    let session = work(&server.host.model);
    let name = "beside".to_owned();
    let done = server.host.ok(Op::SessionRename { session, name });
    let next = opened.journal_seq + 1;
    let commit = opened
        .store
        .commit(&done.transition, &Beside::default(), next, server.now());
    commit.unwrap();
    // From now on losing its log is noticed, as for any other store.
    let (_dir, copied) = copy(&path);
    std::fs::remove_file(end(&copied, "-wal")).unwrap();
    let lost = Store::open(&copied, server.now()).unwrap();
    assert_eq!(lost.unseen[0].table, "log");
}

/// Such a store is read twice, and what the first reading put right is said.
#[test]
fn a_restored_store_says_what_was_damaged_in_it() {
    let (server, backup, was) = moved_on();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v2.sqlite3");
    std::fs::copy(&backup, &path).unwrap();
    let damage = "UPDATE blocks SET alias = 900 WHERE rowid = 1";
    assert_eq!(raw(&path).execute(damage, []).unwrap(), 1);
    let opened = Store::open(&path, server.now()).unwrap();
    assert_eq!(opened.model, was);
    assert!(opened.mended);
    assert_eq!(opened.unseen.len(), 1);
}

/// Copying the backup over a damaged store leaves the old log beside it.
#[test]
fn a_backup_takes_the_place_of_a_damaged_store_and_all_of_it_is_kept() {
    let (server, backup, was) = moved_on();
    let (dir, path) = copy(&server.path());
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[4096..].fill(0x5a);
    std::fs::write(&path, bytes).unwrap();
    let old = [path.clone(), end(&path, "-wal")].map(|file| std::fs::read(file).unwrap());

    let copies = dir.path().join("backups/v2.sqlite3");
    std::fs::create_dir_all(&copies).unwrap();
    let backup_here = copies.join("before.sqlite3");
    std::fs::copy(&backup, &backup_here).unwrap();
    let refused = Store::open(&path, server.now()).unwrap_err().to_string();
    assert!(refused.contains("Store::restore"), "{refused}");
    assert!(refused.contains("before.sqlite3"), "{refused}");

    let aside = Store::restore(&path, &backup_here, server.now()).unwrap();
    let kept: Vec<_> = aside.iter().map(|at| std::fs::read(at).unwrap()).collect();
    assert_eq!(kept[..2], old);
    assert_eq!(
        std::fs::read(&backup_here).unwrap(),
        std::fs::read(&backup).unwrap()
    );
    let opened = Store::open(&path, server.now()).unwrap();
    assert_eq!(opened.model, was);
    assert!(!opened.mended, "{:?}", opened.unseen);
    drop(opened);
    let left = files(dir.path());
    let left = left
        .keys()
        .filter(|at| at.to_str().unwrap().contains("restoring"));
    assert_eq!(left.count(), 0);
}

/// One that can't be used changes nothing, and neither does a store in use.
#[test]
fn a_bad_backup_leaves_everything_as_it_was() {
    let (server, backup, _) = moved_on();
    let (dir, path) = copy(&server.path());
    let bad = dir.path().join("bad.sqlite3");
    let other = dir.path().join("other.sqlite3");
    std::fs::copy(&backup, &bad).unwrap();
    let mut bytes = std::fs::read(&bad).unwrap();
    bytes[4096..].fill(0x5a);
    std::fs::write(&bad, bytes).unwrap();
    std::fs::write(&other, "not a store at all").unwrap();
    std::fs::write(dir.path().join("v2.sqlite3.lock"), "").unwrap();
    let before = files(dir.path());
    for from in [&bad, &other, &dir.path().join("nothing.sqlite3")] {
        let error = Store::restore(&path, from, server.now()).unwrap_err();
        assert!(
            matches!(&error, Error::BadBackup { backup, .. } if backup == from),
            "{error:?}"
        );
        assert_eq!(files(dir.path()), before);
    }
    let used = Store::restore(&server.path(), &backup, server.now()).unwrap_err();
    assert!(matches!(used, Error::InUse(_)), "{used:?}");
}

/// The store itself is gone; what is left of it still moves aside. A second
/// restore in the same moment takes nothing over.
#[test]
fn a_restore_needs_no_store_and_never_writes_over_what_it_kept() {
    let (server, backup, was) = moved_on();
    let (dir, path) = copy(&server.path());
    std::fs::remove_file(&path).unwrap();
    let now = server.now();
    let first = Store::restore(&path, &backup, now).unwrap();
    assert_eq!(first.len(), 1, "{first:?}");
    let second = Store::restore(&path, &backup, now).unwrap();
    assert!(second.iter().all(|at| !first.contains(at)));
    assert_eq!(Store::open(&path, now).unwrap().model, was);
    drop(dir);
}

/// The store says a log follows, and the one there holds nothing.
#[test]
fn an_emptied_log_may_have_held_something() {
    let (mut server, ..) = moved_on();
    let (_dir, path) = copy(&server.path());
    let now = server.now();
    // As after a start: folded in, and then written to.
    let mut opened = Store::open(&path, now).unwrap();
    let session = opened.model.tabs().next().unwrap().session;
    let host = &mut server.host;
    host.model = opened.model.clone();
    let name = "after".to_owned();
    let done = host.ok(Op::SessionRename { session, name });
    let next = opened.journal_seq + 1;
    let beside = Beside::default();
    let commit = opened.store.commit(&done.transition, &beside, next, now);
    commit.unwrap();
    for left in [0, 32] {
        let (_dir, copied) = copy(&path);
        let log = end(&copied, "-wal");
        let bytes = std::fs::read(&log).unwrap();
        std::fs::write(&log, &bytes[..left]).unwrap();
        let again = Store::open(&copied, now).unwrap();
        assert_eq!(again.unseen.len(), 1, "{left}");
        assert_eq!(again.unseen[0].table, "log");
        assert!(again.unseen[0].reason.contains("may be missing"));
        assert!(again.model.next_alias() > host.model.next_alias());
        assert!(!stays_mended(again, &copied, now), "{left}");
    }
    // Whole, stopped cleanly, or only just made: nothing to say.
    let (_dir, copied) = copy(&path);
    for _ in 0..2 {
        assert!(!Store::open(&copied, now).unwrap().mended);
    }
}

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

/// SQLite itself only says "disk I/O error".
#[test]
#[cfg(target_os = "macos")]
#[ignore = "mounts a small disk image; run by hand"]
fn a_full_disk_is_called_one() {
    let server = busy_and(false);
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let done = std::process::Command::new("hdiutil").args(args).output();
        let done = done.unwrap();
        assert!(done.status.success(), "{done:?}");
    };
    let (image, disk) = (dir.path().join("full.dmg"), dir.path().join("disk"));
    let (image, at) = (image.to_str().unwrap(), disk.to_str().unwrap());
    run(&["create", "-quiet", "-size", "8m", "-fs", "HFS+", image]);
    let _detach = Detach(at);
    run(&["attach", "-quiet", "-nobrowse", "-mountpoint", at, image]);
    let path = crate::support::crashed(&server.path(), &disk);
    drop(std::fs::remove_file(end(&path, "-shm")));
    std::fs::write(end(&path, ".lock"), "").unwrap();
    let mut filler = std::fs::File::create(disk.join("filler")).unwrap();
    for size in [65_536, 4096, 512, 1] {
        while std::io::Write::write(&mut filler, &vec![1; size]).is_ok_and(|n| n > 0) {}
    }
    let before = std::fs::read(&path).unwrap();
    let full = Store::open(&path, server.now()).unwrap_err();
    assert!(matches!(full, Error::Full(_)), "{full:?}");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    drop(filler);
    std::fs::remove_file(disk.join("filler")).unwrap();
    let after = Store::open(&path, server.now()).unwrap();
    assert_eq!(after.model, server.host.model);
}

/// Takes the disk image away again, also after a failure.
#[cfg(target_os = "macos")]
struct Detach<'a>(&'a str);

#[cfg(target_os = "macos")]
impl Drop for Detach<'_> {
    fn drop(&mut self) {
        let args = ["detach", "-quiet", "-force", self.0];
        drop(std::process::Command::new("hdiutil").args(args).status());
    }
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
