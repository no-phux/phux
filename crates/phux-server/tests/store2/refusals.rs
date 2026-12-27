//! What the store will not touch.

use phux_core::Stamp;
use phux_core::block::Op;
use phux_server::org_store::v2::{Beside, Error, READS, Seed, Store};

use crate::host::Host;
use crate::server::{Server, busy};
use crate::support::{crashed, files, raw, reseal};

fn seed() -> Seed {
    Seed::new(Host::new().model.into_rows())
}

#[test]
fn a_file_for_newer_readers_is_refused_unchanged() {
    let server = busy();
    let dir = tempfile::tempdir().unwrap();
    // Copied while open, so that part of it is only in the write-ahead file.
    let path = crashed(&server.path(), dir.path());
    let db = raw(&path);
    db.set_db_config(
        rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE,
        true,
    )
    .unwrap();
    db.execute(
        "UPDATE meta SET v = ?1 WHERE k = 'min_reader'",
        [(READS + 1).to_be_bytes().as_slice()],
    )
    .unwrap();
    reseal(&db, "meta");
    drop(db);
    let held = |dir| {
        let mut held = files(dir);
        // SQLite rebuilds its index of the write-ahead file at will.
        held.retain(|path, _| {
            let name = path.to_str().unwrap();
            !["-shm", ".lock"].iter().any(|end| name.ends_with(end))
        });
        held
    };
    let before = held(dir.path());
    let refused = Store::open(&path, Stamp(9)).unwrap_err();
    assert!(
        matches!(refused, Error::TooNew { needs, reads: READS } if needs == READS + 1),
        "{refused}"
    );
    assert!(matches!(
        Store::create(&path, &seed(), Stamp(9)),
        Err(Error::Exists(_))
    ));
    assert_eq!(held(dir.path()), before);
}

#[test]
fn a_newer_format_that_old_readers_may_read_is_not_refused() {
    let server = Server::new();
    let path = server.path();
    let (_dir, _, now) = server.stop();
    let db = raw(&path);
    db.execute(
        "UPDATE meta SET v = ?1 WHERE k = 'format'",
        [99_u32.to_be_bytes().as_slice()],
    )
    .unwrap();
    reseal(&db, "meta");
    drop(db);
    drop(Store::open(&path, now).unwrap());
    let format: Vec<u8> = raw(&path)
        .query_row("SELECT v FROM meta WHERE k = 'format'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(format, 99_u32.to_be_bytes(), "still says who wrote it");
}

#[test]
fn a_1x_store_is_never_opened_or_changed() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("org-v1.sqlite3");
    let store = raw(&old);
    store.pragma_update(None, "journal_mode", "WAL").unwrap();
    let written = include_str!("../fixtures/frozen/org-store/0001.sql");
    store.execute_batch(written).unwrap();
    // Its newest commits are only in the write-ahead file.
    let copies = tempfile::tempdir().unwrap();
    let named_old = crashed(&old, copies.path());
    let named_new = copies.path().join("v2.sqlite3");
    std::fs::copy(&named_old, &named_new).unwrap();
    drop(store);
    std::fs::write(copies.path().join("text-v2.sqlite3"), "not a database").unwrap();
    let before = files(copies.path());
    for path in [
        &named_old,
        &named_new,
        &copies.path().join("text-v2.sqlite3"),
    ] {
        let opened = Store::open(path, Stamp(1)).unwrap_err();
        assert!(matches!(opened, Error::NotOurs(_)), "{opened}");
        let made = Store::create(path, &seed(), Stamp(1)).unwrap_err();
        assert!(matches!(made, Error::NotOurs(_)), "{made}");
    }
    // Not even one that does not exist yet.
    let absent = dir.path().join("other-v1.sqlite3");
    let made = Store::create(&absent, &seed(), Stamp(1)).unwrap_err();
    assert!(matches!(made, Error::NotOurs(_)), "{made}");
    assert!(!absent.exists());
    // Beside a 1.x store it says what is missing.
    let beside = Store::open(&dir.path().join("org-v2.sqlite3"), Stamp(1)).unwrap_err();
    assert!(
        matches!(&beside, Error::OnlyOld(path) if *path == old),
        "{beside}"
    );
    assert_eq!(files(copies.path()), before);
}

#[test]
fn a_1x_server_would_refuse_a_2_0_store() {
    let server = Server::new();
    let path = server.path();
    let _dir = server.stop();
    // Every one of them refuses what is above 1, the only number they wrote.
    let version: i64 = raw(&path)
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert!(version > 1, "{version}");
}

#[test]
fn the_profiles_of_1x_are_out_of_bounds() {
    let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
    for profile in ["phux", "phux-dev"] {
        // Inside a directory that is not there, so that even a store that
        // forgot to ask could not make a file.
        let dir = home
            .join(".local/state")
            .join(profile)
            .join("no-such-store2-test");
        assert!(!dir.exists());
        let path = dir.join("v2.sqlite3");
        let made = Store::create(&path, &seed(), Stamp(1)).unwrap_err();
        assert!(matches!(made, Error::Refused(_)), "{made}");
        let opened = Store::open(&path, Stamp(1)).unwrap_err();
        assert!(matches!(opened, Error::Refused(_)), "{opened}");
    }
}

#[test]
fn one_server_at_a_time() {
    let server = Server::new();
    let second = Store::open(&server.path(), Stamp(1)).unwrap_err();
    assert!(matches!(second, Error::InUse(_)), "{second}");
    let path = server.path();
    let (_dir, _, now) = server.stop();
    Store::open(&path, now).unwrap();
}

/// A program that is just being started has a copy of every open file until
/// it runs. The lock must not last as long as that.
#[test]
fn a_child_that_is_starting_does_not_keep_the_lock() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let server = Server::new();
    let path = server.path();
    let (_dir, _, now) = server.stop();
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while !done.load(Ordering::Relaxed) {
                    std::process::Command::new("true").status().unwrap();
                }
            });
        }
        let opened = (0..150).try_for_each(|_| Store::open(&path, now).map(drop));
        done.store(true, Ordering::Relaxed);
        opened.unwrap();
    });
}

#[test]
fn a_foreign_write_ends_this_servers_writes() {
    let mut server = Server::new();
    let session = server.session("work", phux_core::SessionLifetime::Persistent);
    raw(&server.path())
        .execute("UPDATE meta SET v = x'00' WHERE k = 'migrated_from'", [])
        .unwrap();
    server.ok(Op::SessionRename {
        session,
        name: "nothing changed, so this is fine".to_owned(),
    });
    let db = raw(&server.path());
    db.execute(
        "INSERT INTO meta (k, v, sum) VALUES ('foreign', x'00', x'')",
        [],
    )
    .unwrap();
    reseal(&db, "meta");
    drop(db);
    let rename = server.host.ok(Op::SessionRename {
        session,
        name: "lost".to_owned(),
    });
    let now = server.now();
    let refused = server
        .store
        .commit(&rename.transition, &Beside::default(), 3, now);
    assert!(matches!(refused, Err(Error::StaleWriter(_))), "{refused:?}");
    let kept = server.after_crash();
    assert_eq!(kept.journal_seq, 2);
}

#[test]
fn nothing_there_is_not_an_empty_store() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v2.sqlite3");
    let opened = Store::open(&path, Stamp(1)).unwrap_err();
    assert!(matches!(opened, Error::Missing(_)), "{opened}");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn the_file_is_private() {
    use std::os::unix::fs::PermissionsExt as _;
    let server = busy();
    for path in files(server.dir.path()).into_keys() {
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "{}", path.display());
    }
}
