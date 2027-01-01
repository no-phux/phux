//! What goes in comes back.

use std::collections::BTreeMap;

use phux_core::block::{
    CloseTarget, Delta, ExternalId, NewBlock, Op, Opaque, Outcome, Payload, Side, YOUNG_MS,
};
use phux_core::{OperationId, SessionLifetime, Stamp};
use phux_server::org_store::v2::{
    Beside, Claimed, Error, RECEIPT_CAP, RECEIPT_HORIZON_MS, Seed, Store,
};

use crate::host::{Host, OUTSIDE, beside, close, detached, new_tab, open, owner};
use crate::server::{
    EVERY_WRITE, NEWER, OPTIONS, SAVED, Server, busy, digest, forget_one, opaque, outside, plain,
};
use crate::support::{raw, reseal};

#[test]
fn every_kind_of_write_comes_back_after_a_crash_and_after_a_stop() {
    let server = busy(); // compares after every commit
    let mut later = Server::new();
    forget_one(&mut later);
    let wrote = server.wrote.union(&later.wrote);
    let wrote: Vec<_> = wrote.map(String::as_str).collect();
    assert_eq!(wrote, EVERY_WRITE);
    let rows = server.host.model.clone().into_rows();
    for (what, left) in [
        ("closes", rows.closes.len()),
        ("owed", rows.owed.len()),
        ("stops", rows.stops.len()),
        ("externals", rows.externals.len()),
        ("receipts", rows.receipts.len()),
    ] {
        assert!(left > 0, "no {what} left to compare");
    }
    let path = server.path();
    let (_dir, model, now) = server.stop();
    let opened = Store::open(&path, now).unwrap();
    assert_eq!(opened.model, model);
    assert!(!opened.mended && opened.claimed.is_empty());
    assert!(opened.store.set_aside().unwrap().is_empty());
}

#[test]
fn a_new_store_holds_all_of_its_seed() {
    let server = busy();
    let block = server.host.model.blocks().next().unwrap().key;
    let lost = Claimed {
        operation: OperationId::from_bytes([0xcc; 16]),
        at: server.now(),
    };
    let payload = Payload {
        options: opaque(OPTIONS),
        saved: Some(opaque(SAVED)),
    };
    let seed = Seed {
        payloads: BTreeMap::from([(block, payload.clone())]),
        claimed: vec![lost],
        journal_seq: 77,
        migrated_from: Some("1.x".to_owned()),
        ..Seed::new(server.host.model.clone().into_rows())
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v2.sqlite3");
    drop(Store::create(&path, &seed, server.now()).unwrap());
    let opened = Store::open(&path, server.now()).unwrap();
    assert!(!opened.mended);
    assert_eq!(opened.model, server.host.model);
    assert_eq!(opened.store.payload(block).unwrap(), Some(payload));
    assert_eq!((opened.claimed, opened.journal_seq), (vec![lost], 77));
    assert!(matches!(
        Store::create(&path, &seed, server.now()),
        Err(Error::InUse(_))
    ));
    drop(opened.store);
    assert!(matches!(
        Store::create(&path, &seed, server.now()),
        Err(Error::Exists(_))
    ));
}

#[test]
fn a_seed_that_breaks_a_rule_makes_no_file() {
    let mut rows = Host::new().model.into_rows();
    rows.sessions.clear();
    let dir = tempfile::tempdir().unwrap();
    let made = Store::create(&dir.path().join("v2.sqlite3"), &Seed::new(rows), Stamp(1));
    assert!(matches!(made, Err(Error::Seed(_))), "{made:?}");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn bytes_that_are_not_the_ones_named_stop_the_whole_commit() {
    let mut server = Server::new();
    let work = server.session("work", SessionLifetime::Persistent);
    let applied = server.host.ok(open(plain(), new_tab(work)));
    let block = applied.reply.blocks[0].block;
    let before = server.after_crash().model;
    let mut long = vec![0; phux_core::block::MAX_OPTIONS_BYTES + 1];
    long[0] = 1;
    let mut huge = applied.transition.clone();
    for delta in &mut huge.deltas {
        if let Delta::PutOptions(_, named) = delta {
            *named = digest(&long);
        }
    }
    let with = |bytes: Vec<u8>| Beside {
        options: BTreeMap::from([(
            block,
            Opaque {
                format: "acme/1".into(),
                bytes: bytes.into(),
            },
        )]),
        ..Beside::default()
    };
    for (transition, beside, why) in [
        (&applied.transition, Beside::default(), "did not come"),
        (&applied.transition, with(NEWER.to_vec()), "not the ones"),
        (&huge, with(long), "too large"),
    ] {
        let now = server.now();
        let refused = server
            .store
            .commit(transition, &beside, 2, now)
            .unwrap_err();
        assert!(refused.to_string().contains(why), "{refused}");
        let kept = server.after_crash();
        assert_eq!(kept.model, before);
        assert_eq!(kept.journal_seq, 1);
    }
    // And the store goes on.
    server.commit(&applied.transition);
}

#[test]
fn a_block_that_goes_takes_its_bytes_and_leaves_its_key() {
    let mut server = Server::new();
    let work = server.session("work", SessionLifetime::Persistent);
    let kept = server.block(plain(), new_tab(work));
    let gone = server.block(plain(), new_tab(work));
    server.end(gone, Outcome::Unobserved);
    let expected = server.host.model.block(gone).unwrap().revision;
    let first = server.host.model.block(gone).unwrap().run.clone().unwrap();
    server.ok(Op::RunAgain {
        block: gone,
        expected,
        options_digest: None,
    });
    assert_eq!(server.store.past_runs(gone).unwrap(), [first]);
    server.ok(close(CloseTarget::Block(gone), 0));
    let store = &server.store;
    assert_eq!(store.payload(gone).unwrap(), None);
    assert!(store.past_runs(gone).unwrap().is_empty());
    assert!(store.is_gone(gone).unwrap() && !store.is_gone(kept).unwrap());
    assert!(store.payload(kept).unwrap().is_some());
}

#[test]
fn what_a_creator_calls_its_block_outlives_the_block() {
    let mut server = Server::new();
    let work = server.session("work", SessionLifetime::Persistent);
    let block = server.announce(outside("talk"), new_tab(work));
    server.ok(close(CloseTarget::Block(block), 0));
    let kept = server.after_crash().model;
    let id: ExternalId = "talk".parse().unwrap();
    let external = kept.external(&OUTSIDE.parse().unwrap(), &id).unwrap();
    assert_eq!(external.block, block);
    assert!(external.closed.is_some());
    assert!(external.last_run.is_some() && external.last_revision.is_some());
}

#[test]
fn a_retry_after_a_crash_is_answered_and_not_carried_out() {
    let mut server = Server::new();
    let work = server.session("work", SessionLifetime::Persistent);
    let applied = server.ok(open(plain(), new_tab(work)));
    let receipt = applied.transition.receipt.clone().unwrap();
    server.host.model = server.after_crash().model;
    let command = phux_core::block::Command {
        operation: receipt.operation,
        op: receipt.op,
    };
    let again = server.host.send(&owner(), &command).unwrap();
    assert!(again.replayed && again.transition.deltas.is_empty());
    assert_eq!(again.reply, applied.reply);
}

#[test]
fn a_receipt_nobody_can_read_still_uses_its_id() {
    let mut server = Server::new();
    let work = server.session("work", SessionLifetime::Persistent);
    let applied = server.ok(open(plain(), new_tab(work)));
    let path = server.path();
    let (_dir, mut model, now) = server.stop();
    let db = raw(&path);
    db.execute(
        "UPDATE receipts SET receipt = '{\"later\":1' WHERE operation = ?1",
        [applied.operation.as_bytes().as_slice()],
    )
    .unwrap();
    drop(db);
    let opened = Store::open(&path, now).unwrap();
    let ids: Vec<_> = opened
        .claimed
        .iter()
        .map(|claimed| claimed.operation)
        .collect();
    assert_eq!(ids, [applied.operation]);
    assert!(opened.mended);
    assert_eq!(opened.unseen[0].record, b"{\"later\":1");
    // Everything but that one is as it was.
    let mut rows = model.into_rows();
    rows.receipts
        .retain(|receipt| receipt.operation != applied.operation);
    model = phux_core::block::Model::load(rows).unwrap();
    assert_eq!(opened.model, model);
    drop(opened.store);
    // It stays used on every later start.
    let again = Store::open(&path, now).unwrap();
    assert!(!again.mended);
    assert_eq!(again.claimed.len(), 1);
    assert_eq!(again.claimed[0].operation, applied.operation);
}

/// As a 2.0 server left it that a 1.x client used: no build has these
/// requests any more.
#[test]
fn a_receipt_of_a_request_that_is_gone_still_uses_its_id() {
    for gone in ["session_await", "session_arrange"] {
        let mut server = Server::new();
        let work = server.session("work", SessionLifetime::Persistent);
        let applied = server.ok(open(plain(), new_tab(work)));
        let path = server.path();
        let (_dir, _, now) = server.stop();
        let db = raw(&path);
        let renamed = "UPDATE receipts SET receipt = replace(receipt, '{\"open\":', ?1)";
        db.execute(renamed, [format!("{{\"{gone}\":")]).unwrap();
        reseal(&db, "receipts");
        drop(db);
        // Nothing is wrong with the row, so it is left as it is, each time.
        for _ in 0..2 {
            let opened = Store::open(&path, now).unwrap();
            assert!(!opened.mended && opened.unseen.is_empty());
            let ids = opened.claimed.iter().map(|claimed| claimed.operation);
            assert_eq!(ids.collect::<Vec<_>>(), [applied.operation]);
            assert!(opened.model.receipt(applied.operation).is_none());
        }
    }
}

#[test]
fn store_and_memory_forget_the_same_receipts() {
    let mut server = Server::new();
    server.check = false;
    let work = server.session("work", SessionLifetime::Persistent);
    // Old ones, half a day apart from the rest and tied among themselves.
    let mut rows = server.host.model.clone().into_rows();
    let pattern = rows.receipts.pop().unwrap();
    for n in 0..RECEIPT_CAP + 3 {
        let mut receipt = pattern.clone();
        receipt.operation = OperationId::from_bytes((u128::MAX - n as u128).to_be_bytes());
        receipt.at = Stamp(2_000 + (n as u64) / 7);
        rows.receipts.push(receipt);
    }
    server.host.model = phux_core::block::Model::load(rows).unwrap();
    let mut server = Server::on(server.host);
    server.check = false;
    for later in [YOUNG_MS + 10_000, RECEIPT_HORIZON_MS + 2_500] {
        server.host.now = later;
        server.ok(Op::SessionRename {
            session: work,
            name: format!("at {later}"),
        });
        let before = Stamp(server.host.now.saturating_sub(RECEIPT_HORIZON_MS));
        let gone = server.prune(before);
        assert!(!gone.is_empty());
        server.assert_kept();
    }
    let left = server.host.model.clone().into_rows().receipts.len();
    assert!(left > 2 && left < RECEIPT_CAP, "{left}");
}

/// `ok` opens the store again after each request and compares.
#[test]
fn the_order_of_sessions_outlives_the_server() {
    let mut server = Server::new();
    let one = server.session("one", SessionLifetime::Persistent);
    let two = server.session("two", SessionLifetime::Persistent);
    server.ok(Op::SessionMove {
        session: two,
        before: Some(one),
    });
    let opened = server.after_crash().model;
    let rank = |key| opened.session(key).unwrap().standing();
    assert!(rank(two) < rank(one));
}

/// A host that asks again within the hour must hear the first answer, however
/// much was asked in between.
#[test]
fn a_full_receipt_table_keeps_the_last_two_hours() {
    let mut server = Server::new();
    server.check = false;
    let work = server.session("work", SessionLifetime::Persistent);
    let mut rows = server.host.model.clone().into_rows();
    let pattern = rows.receipts.pop().unwrap();
    let now = 10 * YOUNG_MS;
    // Nine too many: five that are old, the rest younger than two hours.
    let mut made = Vec::new();
    for n in 0..RECEIPT_CAP + 9 {
        let mut receipt = pattern.clone();
        receipt.operation = OperationId::from_bytes((u128::MAX - n as u128).to_be_bytes());
        receipt.at = Stamp(now - YOUNG_MS + n as u64 - 5);
        made.push(receipt.at.as_millis());
        rows.receipts.push(receipt);
    }
    server.host.model = phux_core::block::Model::load(rows).unwrap();
    let mut server = Server::on(server.host);
    server.check = false;
    let mut lengths = Vec::new();
    for later in [0, 3, 99] {
        server.host.now = now + later;
        server.ok(Op::SessionRename {
            session: work,
            name: format!("at {later}"),
        });
        made.push(server.host.now);
        server.prune(Stamp(0));
        server.assert_kept();
        let kept = server.host.model.clone().into_rows().receipts;
        let mut kept: Vec<_> = kept.iter().map(|receipt| receipt.at.as_millis()).collect();
        kept.sort_unstable();
        // The newest, as many as are young, or as many as there is room for.
        let young = made.iter().filter(|at| **at >= server.host.now - YOUNG_MS);
        let most = young.count().max(RECEIPT_CAP);
        assert!(kept == made[made.len() - most..], "after {later} ms");
        lengths.push(kept.len());
    }
    assert!(lengths[0] > lengths[1] && lengths[1] > RECEIPT_CAP);
    assert_eq!(lengths[2], RECEIPT_CAP);
}

#[test]
fn a_tombstone_goes_after_thirty_days() {
    let mut server = Server::new();
    let work = server.session("work", SessionLifetime::Persistent);
    let block = server.block(plain(), new_tab(work));
    server.ok(close(CloseTarget::Block(block), 0));
    let day = 24 * 60 * 60 * 1000;
    for (days, gone) in [(29, true), (2, false)] {
        server.host.now += days * day;
        let memory = Stamp(server.host.now - RECEIPT_HORIZON_MS);
        server.check = false;
        server.ok(Op::SessionRename {
            session: work,
            name: format!("day {days}"),
        });
        server.prune(memory);
        assert_eq!(server.store.is_gone(block).unwrap(), gone);
    }
}

/// A block that ended leaves its last run behind.
#[test]
fn a_past_run_outlives_its_block_for_thirty_days() {
    let mut server = Server::new();
    server.check = false;
    let work = server.session("work", SessionLifetime::Persistent);
    let block = server.block(plain(), new_tab(work));
    let run = server.host.model.block(block).unwrap().run.clone().unwrap();
    let mut closed = server.host.ok(close(CloseTarget::Block(block), 0));
    let last = Delta::PastRun(block, run.clone().into());
    closed.transition.deltas.push(last);
    server.commit(&closed.transition);
    assert_eq!(
        server.store.past_runs(block).unwrap(),
        std::slice::from_ref(&run)
    );
    let kept = server.after_crash();
    assert!(!kept.mended, "{:?}", kept.unseen);
    let day = 24 * 60 * 60 * 1000;
    for (days, left) in [(29, 1), (2, 0)] {
        server.host.now += days * day;
        server.ok(Op::SessionRename {
            session: work,
            name: format!("day {days}"),
        });
        assert_eq!(server.store.past_runs(block).unwrap().len(), left);
    }
}

#[test]
fn a_snapshot_is_the_store_and_leaves_it_alone() {
    let mut server = busy();
    let copy = server.store.snapshot("before").unwrap();
    assert!(copy.starts_with(server.dir.path().join("backups")));
    // The store may still be written, so the copy was not a foreign write.
    let before = server.host.model.clone();
    let session = server.host.model.sessions().last().unwrap().key;
    server.ok(Op::SessionRename {
        session,
        name: "after the copy".to_owned(),
    });
    let restored = server.dir.path().join("restored.sqlite3");
    std::fs::copy(&copy, &restored).unwrap();
    let opened = Store::open(&restored, server.now()).unwrap();
    assert_eq!(opened.model, before);
    assert!(!opened.mended);
}

/// A few hundred random requests, compared after each.
#[test]
fn any_order_of_requests_comes_back() {
    let mut server = busy();
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut pick = |of: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        usize::try_from(seed % of as u64).unwrap()
    };
    let mut carried = 0;
    for n in 0..300 {
        let blocks: Vec<_> = server.host.model.blocks().map(|block| block.key).collect();
        let sessions: Vec<_> = server.host.model.sessions().map(|s| s.key).collect();
        let block = blocks[pick(blocks.len())];
        let other = blocks[pick(blocks.len())];
        let session = sessions[pick(sessions.len())];
        let op = match pick(9) {
            0 => open(plain(), new_tab(session)),
            1 => open(plain(), beside(block, Side::Below)),
            2 => open(
                NewBlock {
                    bound_to: Some(block),
                    ..plain()
                },
                detached(session),
            ),
            3 => Op::Place {
                block,
                at: beside(other, Side::Left),
            },
            4 => close(CloseTarget::Block(block), 5000 * u32::from(n % 2 == 0)),
            5 => Op::UndoClose { close: None },
            6 => Op::BlockRename {
                block,
                name: Some(format!("name {n}")),
                apart: None,
            },
            7 => Op::Swap { a: block, b: other },
            _ => Op::Place {
                block,
                at: detached(session),
            },
        };
        carried += usize::from(server.try_as(&owner(), op).is_ok());
    }
    assert!(carried > 100, "{carried}");
}
