//! A restore gives out no number and no generation a second time.

use std::collections::BTreeSet;
use std::path::Path;

use phux_core::block::{Alias, BlockKey, Caller, CreatorName};
use phux_core::{OperationId, Stamp};
use phux_server::org_store::v2::{Seed, Store, Whose};

use crate::server::{beside_of, busy_and, plain};
use crate::support::{copy, end, raw, register, work};

/// What was given out after the backup was taken is not given out again.
#[test]
fn a_restored_store_repeats_no_number_and_no_generation() {
    let mut server = busy_and(false);
    let backup = server.store.snapshot("before").unwrap();
    let known: CreatorName = crate::host::LOCAL.parse().unwrap();
    let new: CreatorName = "acme.later".parse().unwrap();
    let none = BTreeSet::new();
    let given = [&known, &new].map(|name| register(&mut server.store, name, 5, &none));
    let session = work(&server.host.model);
    let block = server.block(plain(), crate::host::new_tab(session));
    let number = server.host.model.block(block).unwrap().alias;
    let (_dir, path) = copy(&server.path());
    Store::restore(&path, &backup, Whose::ThisHost, server.now()).unwrap();
    let mut opened = Store::open(&path, server.now()).unwrap();
    assert!(opened.model.next_alias() > number);
    for (name, given) in [&known, &new].into_iter().zip(given) {
        let next = register(&mut opened.store, name, 6, &none);
        assert!(next > given, "{name}: {next} after {given}");
    }
}

/// Give out numbers and generations at `path`, as a server on it would.
fn give_out(path: &Path, now: Stamp, given: &mut Given) {
    let mut opened = Store::open(path, now).unwrap();
    let mut host = crate::host::Host::new();
    host.model = opened.model;
    host.now = now.0;
    let mut seq = opened.journal_seq;
    let session = work(&host.model);
    for n in 0..3 {
        seq += 1;
        given.operations += 1;
        // Core's test host counts its keys from the start again.
        let mut new = plain();
        new.key = Some(BlockKey::from_bytes((given.operations << 8).to_be_bytes()));
        let op = crate::host::open(new, crate::host::detached(session));
        let command = phux_core::block::Command {
            operation: OperationId::from_bytes(given.operations.to_be_bytes()),
            op,
        };
        let applied = host.send(&Caller::server(), &command).unwrap();
        let block = applied.reply.blocks[0];
        assert!(given.numbers.insert(block.alias), "{} again", block.alias.0);
        let beside = beside_of(&applied.transition);
        let commit = opened
            .store
            .commit(&applied.transition, &beside, seq, Stamp(host.now));
        commit.unwrap();
        for name in [crate::host::LOCAL, "acme.later"] {
            let creator: CreatorName = name.parse().unwrap();
            let next = register(&mut opened.store, &creator, n, &BTreeSet::new());
            let is_new = given.generations.insert((name, next));
            assert!(is_new, "{name}: {next} again");
        }
    }
}

#[derive(Default)]
struct Given {
    numbers: BTreeSet<Alias>,
    generations: BTreeSet<(&'static str, u64)>,
    operations: u128,
}

/// Two stores from one moment would skip to the same place, unless each looks
/// at the one it replaces.
#[test]
fn undoing_a_restore_again_and_again_repeats_nothing() {
    let server = busy_and(false);
    let backup = server.store.snapshot("before").unwrap();
    let (_dir, path) = copy(&server.path());
    let now = server.now();
    let mut given = Given {
        operations: 0xff << 64,
        ..Given::default()
    };
    give_out(&path, now, &mut given);
    let mut from = backup.clone();
    for step in 0..5 {
        let done = Store::restore(&path, &from, Whose::ThisHost, now).unwrap();
        assert!(done.is_certain, "{step}");
        // What was just replaced, and once the backup again.
        from = if step == 2 {
            backup.clone()
        } else {
            done.kept[0].clone()
        };
        give_out(&path, now, &mut given);
    }
}

/// More was given out since than any fixed skip would allow for.
#[test]
fn an_old_backup_goes_on_after_the_store_it_replaces() {
    let server = busy_and(false);
    let backup = server.store.snapshot("before").unwrap();
    let mut rows = server.host.model.clone().into_rows();
    rows.next_alias.0 += 1_200;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v2.sqlite3");
    let next = rows.next_alias;
    drop(Store::create(&path, &Seed::new(rows), server.now()).unwrap());
    let done = Store::restore(&path, &backup, Whose::ThisHost, server.now()).unwrap();
    assert!(done.is_certain);
    let opened = Store::open(&path, server.now()).unwrap();
    assert!(opened.model.next_alias() > next);
}

/// Then nothing proves how far it had come. The caller hears that, and the
/// stores from earlier restores still count.
#[test]
fn an_unreadable_store_is_skipped_far_past_and_the_caller_is_told() {
    let server = busy_and(false);
    let backup = server.store.snapshot("before").unwrap();
    let now = server.now();
    let was = server.host.model.next_alias().0;
    for how in ["damaged", "gone", "without its log", "a damaged counter"] {
        let (_dir, path) = copy(&server.path());
        let mut given = Given {
            operations: 0xff << 64,
            ..Given::default()
        };
        Store::restore(&path, &backup, Whose::ThisHost, now).unwrap();
        give_out(&path, now, &mut given);
        // This one is kept, and the next is not read.
        Store::restore(&path, &backup, Whose::ThisHost, now).unwrap();
        give_out(&path, now, &mut given);
        match how {
            "damaged" => {
                let mut bytes = std::fs::read(&path).unwrap();
                bytes[4096..].fill(0x5a);
                std::fs::write(&path, bytes).unwrap();
            }
            "gone" => std::fs::remove_file(&path).unwrap(),
            "a damaged counter" => {
                let damage = "UPDATE creators SET generation = 'x' WHERE name = 'acme.later'";
                assert_eq!(raw(&path).execute(damage, []).unwrap(), 1);
            }
            _ => {
                // As a server that is killed leaves it, and then the log goes.
                let running = Store::open(&path, now).unwrap();
                let (_other, crashed) = copy(&path);
                drop(running);
                std::fs::copy(&crashed, &path).unwrap();
                drop(std::fs::remove_file(end(&path, "-wal")));
            }
        }
        let done = Store::restore(&path, &backup, Whose::ThisHost, now).unwrap();
        assert!(!done.is_certain, "{how}");
        let next = Store::open(&path, now).unwrap().model.next_alias().0;
        assert!(next > was + 1_000_000, "{how}: {next}");
        give_out(&path, now, &mut given);
        // The next one can be read again.
        let done = Store::restore(&path, &backup, Whose::ThisHost, now).unwrap();
        assert!(done.is_certain, "{how}");
        give_out(&path, now, &mut given);
    }
}
