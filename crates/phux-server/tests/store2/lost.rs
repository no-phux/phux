//! A store with a part missing is never called empty.

use std::collections::BTreeSet;

use phux_core::Stamp;
use phux_core::block::CreatorName;
use phux_server::org_store::v2::Error;
use phux_server::org_store::v2::Seed;
use phux_server::org_store::v2::Store;
use rusqlite::types::Value;

use crate::server::busy;
use crate::support::copy;
use crate::support::empty;
use crate::support::end;
use crate::support::files;
use crate::support::flip;
use crate::support::raw;
use crate::support::register;
use crate::support::stays_mended;

/// Whatever happens to the write-ahead file, the store is never called empty,
/// nothing can be made in its place, and the loss is said.
#[test]
fn a_store_is_never_missing_while_a_part_of_it_is_left() {
    let server = busy();
    for how in [
        "header",
        "first frame",
        "middle frame",
        "last frame",
        "no file",
        "main empty",
        "main gone",
        "main half",
    ] {
        let (dir, path) = copy(&server.path());
        let wal = end(&path, "-wal");
        let size = usize::try_from(wal.metadata().unwrap().len()).unwrap();
        let frames = (size - 32) / 4120;
        match how {
            "header" => flip(&wal, 17),
            "first frame" => flip(&wal, 500),
            "middle frame" => flip(&wal, 32 + frames / 2 * 4120 + 500),
            "last frame" => flip(&wal, 32 + (frames - 1) * 4120 + 500),
            "no file" => std::fs::remove_file(&wal).unwrap(),
            "main empty" => std::fs::write(&path, "").unwrap(),
            "main gone" => std::fs::remove_file(&path).unwrap(),
            _ => {
                let bytes = std::fs::read(&path).unwrap();
                std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
            }
        }
        let before = std::fs::read(&wal).ok();
        let made = Store::create(&path, &empty(), Stamp(9)).unwrap_err();
        let refused = matches!(made, Error::Exists(_) | Error::Damaged { .. });
        assert!(refused, "{how}: {made:?}");
        assert_eq!(std::fs::read(&wal).ok(), before, "{how}");
        match Store::open(&path, server.now()) {
            Ok(opened) => {
                assert!(!how.starts_with("main"), "{how}");
                assert!(opened.mended, "{how}");
                assert_eq!(opened.unseen[0].table, "log", "{how}");
                // The damaged file is kept beside the store.
                let kept = files(dir.path());
                let kept = kept.iter().find(|(path, _)| {
                    let path = path.to_str().unwrap();
                    path.contains("/backups/") && path.contains("/damaged-")
                });
                assert_eq!(kept.map(|(_, bytes)| bytes), before.as_ref(), "{how}");
                drop(opened);
                let again = Store::open(&path, server.now()).unwrap();
                assert!(!again.mended, "{how}");
            }
            Err(error) => {
                assert!(how.starts_with("main"), "{how}: {error:?}");
                assert!(matches!(error, Error::Damaged { .. }), "{how}: {error:?}");
            }
        }
    }
}

/// Generations and numbers given out in commits that are gone are not given
/// out again.
#[test]
fn what_a_lost_log_gave_out_is_not_given_out_again() {
    let mut server = busy();
    let name: CreatorName = "acme.gen".parse().unwrap();
    let given = register(&mut server.store, &name, 1, &BTreeSet::new());
    let (_dir, path) = copy(&server.path());
    std::fs::remove_file(end(&path, "-wal")).unwrap();
    let opened = Store::open(&path, server.now()).unwrap();
    assert_eq!(opened.store.creator(&name).unwrap(), None, "it is lost");
    assert!(opened.model.next_alias() > server.host.model.next_alias());
    let known: CreatorName = crate::host::LOCAL.parse().unwrap();
    let mut store = opened.store;
    let next = register(&mut store, &known, 1, &BTreeSet::new());
    assert!(next > 1_000_000, "{next}, after {given}");
}

/// Making it ended after its first commit and before that was folded in, and
/// then the write-ahead file was damaged.
#[test]
fn a_store_with_a_damaged_log_is_not_an_unfinished_one() {
    let from = tempfile::tempdir().unwrap();
    let path = from.path().join("v2.sqlite3");
    let db = raw(&path);
    db.pragma_update(None, "application_id", i32::from_be_bytes(*b"phx2"))
        .unwrap();
    db.pragma_update(None, "journal_mode", "WAL").unwrap();
    db.execute_batch("CREATE TABLE records (record TEXT)")
        .unwrap();
    for damaged in [true, false] {
        let (_dir, copied) = copy(&path);
        if damaged {
            flip(&end(&copied, "-wal"), 500);
        }
        let opened = Store::open(&copied, Stamp(1)).unwrap_err();
        assert!(matches!(opened, Error::Damaged { .. }), "{opened:?}");
        let made = Store::create(&copied, &empty(), Stamp(1)).unwrap_err();
        assert!(matches!(made, Error::Damaged { .. }), "{made:?}");
    }
}

#[test]
fn a_store_is_whole_without_its_log_once_it_is_made() {
    let server = busy();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v2.sqlite3");
    let seed = Seed::new(server.host.model.clone().into_rows());
    let store = Store::create(&path, &seed, server.now()).unwrap();
    let (_dir, copied) = copy(&path);
    drop(store);
    std::fs::remove_file(end(&copied, "-wal")).unwrap();
    let opened = Store::open(&copied, server.now()).unwrap();
    assert_eq!(
        opened.model.blocks().count(),
        server.host.model.blocks().count()
    );
}

/// Only a conversion, which says so, may make a store beside a 1.x one.
#[test]
fn a_1x_store_is_never_hidden_by_an_empty_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v2.sqlite3");
    let old = dir.path().join("v1.sqlite3");
    // What a kill leaves before the first commit: the file's identity.
    let db = raw(&path);
    db.pragma_update(None, "application_id", i32::from_be_bytes(*b"phx2"))
        .unwrap();
    db.pragma_update(None, "user_version", 2).unwrap();
    drop(db);
    let alone = Store::open(&path, Stamp(1)).unwrap_err();
    assert!(matches!(alone, Error::Unfinished(_)), "{alone:?}");
    std::fs::write(&old, "old").unwrap();
    for unfinished in [true, false] {
        if !unfinished {
            std::fs::remove_file(&path).unwrap();
        }
        let opened = Store::open(&path, Stamp(1)).unwrap_err();
        assert!(
            matches!(&opened, Error::OnlyOld(at) if *at == old),
            "{opened:?}"
        );
        let made = Store::create(&path, &empty(), Stamp(1)).unwrap_err();
        assert!(
            matches!(&made, Error::OnlyOld(at) if *at == old),
            "{made:?}"
        );
    }
    let seed = Seed {
        migrated_from: Some("v1.sqlite3".to_owned()),
        ..empty()
    };
    drop(Store::create(&path, &seed, Stamp(1)).unwrap());
    drop(Store::open(&path, Stamp(1)).unwrap());
}

/// One index entry that leads nowhere used to add a row to `quarantine` on
/// every start.
#[test]
fn a_damaged_index_is_built_anew() {
    let server = busy();
    let path = server.path();
    let (_dir, model, now) = server.stop();
    let bytes = std::fs::read(&path).unwrap();
    let db = raw(&path);
    let page = |name: &str| {
        let sql = "SELECT rootpage FROM sqlite_schema WHERE name = ?1";
        let page: u32 = db.query_row(sql, [name], |row| row.get(0)).unwrap();
        page as usize
    };
    let key = model.blocks().next().unwrap().key;
    let index = (page("sqlite_autoindex_blocks_1") - 1) * 4096;
    let at = bytes[index..index + 4096]
        .windows(16)
        .position(|w| w == key.as_bytes());
    drop(db);
    let mut damaged = bytes;
    damaged[index + at.unwrap() + 3] ^= 1;
    std::fs::write(&path, damaged).unwrap();
    let opened = Store::open(&path, now).unwrap();
    assert_eq!(opened.model, model);
    assert!(opened.mended);
    assert_eq!(opened.unseen.len(), 1);
    assert_eq!(opened.unseen[0].table, "index");
    assert!(!stays_mended(opened, &path, now));
    let count: Value = raw(&path)
        .query_row(
            "SELECT COUNT(*) FROM blocks WHERE key = ?1",
            [key.as_bytes().as_slice()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, Value::Integer(1));
}
