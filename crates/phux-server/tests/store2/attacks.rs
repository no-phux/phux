//! Attacks a review made on the store, kept so that none works again.

use std::collections::BTreeSet;

use phux_core::Stamp;
use phux_core::block::CreatorName;
use phux_core::block::Model;
use phux_core::block::Op;
use phux_core::block::Side;
use phux_server::org_store::v2::Beside;
use phux_server::org_store::v2::Error;
use phux_server::org_store::v2::Store;

use crate::host::beside;
use crate::host::new_tab;
use crate::host::open;
use crate::server::Server;
use crate::server::beside_of;
use crate::server::busy;
use crate::server::plain;
use crate::support::copy;
use crate::support::empty;
use crate::support::end;
use crate::support::raw;
use crate::support::register;
use crate::support::stays_mended;
use crate::support::work;

#[test]
fn an_empty_record_stops_only_its_row() {
    let server = busy();
    for (table, column) in [
        ("blocks", "record"),
        ("sessions", "record"),
        ("tabs", "record"),
        ("blocks", "revision"),
        ("receipts", "receipt"),
        ("payloads", "options"),
        ("creators", "generation"),
    ] {
        let (_dir, path) = copy(&server.path());
        let db = raw(&path);
        db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA writable_schema = ON;")
            .unwrap();
        let sql = "UPDATE sqlite_schema SET sql = replace(sql, 'NOT NULL', '') WHERE name = ?1";
        db.execute(sql, [table]).unwrap();
        db.execute_batch("PRAGMA writable_schema = RESET;").unwrap();
        let sql = format!("UPDATE {table} SET {column} = NULL WHERE rowid = 1");
        assert_eq!(db.execute(&sql, []).unwrap(), 1);
        drop(db);
        let opened = Store::open(&path, server.now()).unwrap();
        assert!(opened.mended, "{table}.{column}");
        assert_eq!(
            opened.model.blocks().count(),
            server.host.model.blocks().count()
        );
        assert!(
            !stays_mended(opened, &path, server.now()),
            "{table}.{column}"
        );
    }
}

/// The text is whole and the checksum says which column is not.
#[test]
fn a_damaged_column_costs_nothing() {
    let server = busy();
    let was = &server.host.model;
    let block = was
        .blocks()
        .find(|b| b.bound_to.is_none() && was.tab_of(b.key).is_some() && b.external.is_none());
    let key = block.unwrap().key;
    for change in [
        "revision = revision + 1",
        "key = zeroblob(16)",
        "flavor = CAST(x'ff' AS TEXT)",
        "session = zeroblob(16)",
        "run_state = NULL",
        "sum = CAST(x'00' || substr(sum, 2) AS BLOB)",
    ] {
        let (_dir, path) = copy(&server.path());
        let sql = format!("UPDATE blocks SET {change} WHERE key = ?1");
        raw(&path)
            .execute(&sql, [key.as_bytes().as_slice()])
            .unwrap();
        let opened = Store::open(&path, server.now()).unwrap();
        assert!(opened.mended, "{change}");
        if change.starts_with("sum") {
            // A checksum that is all wrong vouches for nothing.
            assert!(opened.model.block(key).is_some());
        } else {
            assert_eq!(opened.model, *was, "{change}");
        }
        assert!(!stays_mended(opened, &path, server.now()), "{change}");
    }
}

#[test]
fn a_damaged_receipt_never_lets_its_request_run_twice() {
    let server = busy();
    let rows = server.host.model.clone().into_rows();
    let real = rows.receipts[0].operation;
    for change in [
        "operation = zeroblob(16)",
        "operation = x'00'",
        "receipt = '{'",
        "receipt = substr(receipt, 1, 60)",
        "at = at + 1",
        "operation = zeroblob(16), receipt = receipt || ' '",
        "operation = x'00', receipt = substr(receipt, 1, 60)",
    ] {
        let (_dir, path) = copy(&server.path());
        let sql = format!("UPDATE receipts SET {change} WHERE operation = ?1");
        let changed = raw(&path).execute(&sql, [real.as_bytes().as_slice()]);
        assert_eq!(changed.unwrap(), 1);
        for first in [true, false] {
            let opened = Store::open(&path, server.now()).unwrap();
            let claimed = opened
                .claimed
                .iter()
                .any(|claimed| claimed.operation == real);
            assert!(claimed || opened.model.receipt(real).is_some(), "{change}");
            assert_eq!(opened.mended, first, "{change}");
            assert_eq!(opened.unseen.len(), 1, "{change}");
        }
    }
}

#[test]
fn a_damaged_counter_locks_nobody_out_and_repeats_nothing() {
    let name: CreatorName = "acme.gen".parse().unwrap();
    for change in [
        "DELETE FROM creators WHERE name = 'acme.gen'",
        "UPDATE creators SET generation = 1 WHERE name = 'acme.gen'",
        "UPDATE creators SET generation = 'x' WHERE name = 'acme.gen'",
        "UPDATE creators SET name = 'acme.gem' WHERE name = 'acme.gen'",
        "UPDATE registrations SET generation = 77 WHERE generation = 3 AND creator = 'acme.gen'",
        "UPDATE registrations SET creator = x'00' WHERE generation = 3 AND creator = 'acme.gen'",
    ] {
        for holds in [true, false] {
            let mut server = Server::new();
            let mut held = BTreeSet::new();
            for proof in 1..=3 {
                let given = register(&mut server.store, &name, proof, &held);
                if proof < 3 && change.contains("generation = 3") {
                    continue;
                }
                held.insert(phux_core::block::CreatorGeneration(given));
            }
            let path = server.path();
            let (_dir, _, now) = server.stop();
            assert_eq!(raw(&path).execute(change, []).unwrap(), 1, "{change}");
            let mut opened = Store::open(&path, now).unwrap();
            assert!(opened.mended && !opened.unseen.is_empty(), "{change}");
            if !holds {
                held.clear();
            }
            let mut last = 3;
            for proof in 4..8 {
                let next = register(&mut opened.store, &name, proof, &held);
                assert!(next > last, "{change}: {next} after {last}");
                last = next;
            }
        }
    }
}

#[test]
fn a_link_is_no_way_into_a_1x_profile_or_to_two_locks() {
    let server = busy();
    let dir = tempfile::tempdir().unwrap();
    let profile = tempfile::tempdir().unwrap();
    for ending in ["", "-wal", "-shm", ".lock"] {
        let path = dir.path().join("v2.sqlite3");
        let link = end(&path, ending);
        // Nothing is there yet, so nothing can be asked of it.
        std::os::unix::fs::symlink(profile.path().join("made"), &link).unwrap();
        let made = Store::create(&path, &empty(), Stamp(1)).unwrap_err();
        assert!(matches!(&made, Error::Link(at) if *at == link), "{made:?}");
        assert_eq!(std::fs::read_dir(profile.path()).unwrap().count(), 0);
        std::fs::remove_file(&link).unwrap();
    }
    let link = dir.path().join("v2.sqlite3");
    std::os::unix::fs::symlink(server.path(), &link).unwrap();
    let second = Store::open(&link, Stamp(1)).unwrap_err();
    assert!(matches!(second, Error::Link(_)), "{second:?}");
    // Through a linked directory it is the same lock.
    let linked = dir.path().join("linked");
    std::os::unix::fs::symlink(server.dir.path(), &linked).unwrap();
    let second = Store::open(&linked.join("v2.sqlite3"), Stamp(1)).unwrap_err();
    assert!(matches!(second, Error::InUse(_)), "{second:?}");
}

#[test]
fn a_server_whose_lock_was_deleted_can_not_write_over_the_next_one() {
    let mut server = busy();
    std::fs::remove_file(end(&server.path(), ".lock")).unwrap();
    let second = Store::open(&server.path(), server.now()).unwrap();
    let session = work(&server.host.model);
    let name = "stale".to_owned();
    let applied = server.host.ok(Op::SessionRename { session, name });
    let (seq, now) = (server.done.len() as u64 + 1, server.now());
    let stale = server
        .store
        .commit(&applied.transition, &Beside::default(), seq, now);
    assert!(matches!(stale, Err(Error::StaleWriter(_))), "{stale:?}");
    drop(second);
}

#[test]
fn a_skipped_or_repeated_commit_is_refused() {
    let mut server = busy();
    let session = work(&server.host.model);
    let before = server.host.model.clone();
    let done = server.done.len() as u64;
    let lost = server.host.ok(open(plain(), new_tab(session)));
    let block = lost.reply.blocks[0].block;
    let next = server.host.ok(open(plain(), beside(block, Side::Right)));
    let now = server.now();
    for given in [done + 2, done, 3, 0, u64::MAX] {
        let beside = beside_of(&next.transition);
        let refused = server.store.commit(&next.transition, &beside, given, now);
        let error = refused.unwrap_err();
        assert!(
            matches!(error, Error::OutOfOrder { needs, given: g } if needs == done + 1 && g == given),
            "{error:?}"
        );
    }
    let kept = server.after_crash();
    assert_eq!((kept.model, kept.journal_seq), (before, done));
    drop(kept.store);
    server.host.model = server.after_crash().model;
    server.host.model.commit(&lost.transition);
    server.commit(&lost.transition);
}

/// Every start says so until the person was told.
#[test]
fn damage_is_reported_until_it_is_seen() {
    let server = busy();
    let backup = server.store.snapshot("earlier").unwrap();
    let path = server.path();
    let (_dir, _, now) = server.stop();
    raw(&path)
        .execute("UPDATE blocks SET record = '{' WHERE rowid = 1", [])
        .unwrap();
    for start in 0..3 {
        let opened = Store::open(&path, now).unwrap();
        assert_eq!(opened.mended, start == 0);
        assert_eq!(opened.unseen[0].record, b"{");
        assert_eq!(opened.backups, std::slice::from_ref(&backup));
    }
    let mut opened = Store::open(&path, now).unwrap();
    let last = opened.unseen.last().unwrap().id;
    opened.store.seen(last, Stamp(77)).unwrap();
    drop(opened);
    raw(&path)
        .execute("UPDATE blocks SET record = '[' WHERE rowid = 2", [])
        .unwrap();
    let opened = Store::open(&path, now).unwrap();
    assert!(
        opened
            .unseen
            .iter()
            .all(|row| row.id > last && row.seen.is_none())
    );
    assert_eq!(opened.unseen[0].record, b"[");
    let all = opened.store.set_aside().unwrap();
    assert_eq!(
        (all[0].record.as_slice(), all[0].seen),
        (&b"{"[..], Some(Stamp(77)))
    );
    drop(opened);
    // Beyond repair, the backup is all there is to offer.
    let bytes = std::fs::read(&path).unwrap();
    std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
    let error = Store::open(&path, now).unwrap_err();
    assert!(
        error.to_string().contains(backup.to_str().unwrap()),
        "{error}"
    );
}

#[test]
fn a_damaged_command_never_runs() {
    let server = busy();
    let block = *server.payloads.keys().next().unwrap();
    let path = server.path();
    let (_dir, _, now) = server.stop();
    let sql = "UPDATE payloads SET options = CAST(x'00' || options AS BLOB) WHERE block = ?1";
    raw(&path)
        .execute(sql, [block.as_bytes().as_slice()])
        .unwrap();
    let opened = Store::open(&path, now).unwrap();
    assert_eq!(opened.unseen[0].table, "payloads");
    assert!(opened.unseen[0].columns.contains("options"));
    assert_eq!(opened.store.payload(block).unwrap(), None);
    // Damaged while it is open, it is refused.
    let other = *server_payload(&opened.store, &opened.model);
    raw(&path)
        .execute(sql, [other.as_bytes().as_slice()])
        .unwrap();
    let read = opened.store.payload(other);
    assert!(matches!(read, Err(Error::Damaged { .. })), "{read:?}");
}

fn server_payload<'a>(store: &Store, model: &'a Model) -> &'a phux_core::block::BlockKey {
    let mut blocks = model.blocks().map(|block| &block.key);
    blocks
        .find(|key| store.payload(**key).unwrap().is_some())
        .unwrap()
}
