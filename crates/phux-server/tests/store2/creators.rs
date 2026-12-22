//! Registrations: no generation is given twice, whatever happens.

use std::collections::BTreeSet;

use phux_core::block::{CloseTarget, CreatorGeneration, CreatorName, Delta};
use phux_core::{SessionLifetime, Stamp};
use phux_server::org_store::v2::{Registration, Store};

use crate::host::{LOCAL, close, new_tab, open};
use crate::server::{Server, busy, plain};
use crate::support::raw;

fn register(store: &mut Store, name: &CreatorName, proof: u8, held: &[u64]) -> u64 {
    let held: BTreeSet<_> = held.iter().copied().map(CreatorGeneration).collect();
    let asked = Registration {
        creator: name,
        declaration: "{\"later\":1}",
        proof_hash: [proof; 32],
        held: &held,
    };
    store.register(&asked, Stamp(5)).unwrap().0
}

#[test]
fn a_generation_is_on_disk_before_the_creator_hears_it() {
    let mut server = Server::new();
    let name: CreatorName = "acme.board".parse().unwrap();
    assert_eq!(server.store.creator(&name).unwrap(), None);
    for expected in 1..4 {
        assert_eq!(register(&mut server.store, &name, 1, &[]), expected);
        // The server dies before it can answer.
        let kept = server.after_crash().store;
        let creator = kept.creator(&name).unwrap().unwrap();
        assert_eq!(creator.generation, CreatorGeneration(expected));
        assert_eq!(creator.declaration.as_deref(), Some("{\"later\":1}"));
        assert_eq!(creator.seen_at, Stamp(5));
    }
}

#[test]
fn a_creator_proves_itself_after_a_restart_while_it_is_held() {
    let mut server = Server::new();
    let name: CreatorName = "acme.board".parse().unwrap();
    let other: CreatorName = "acme.other".parse().unwrap();
    assert_eq!(register(&mut server.store, &name, 1, &[]), 1);
    assert_eq!(register(&mut server.store, &name, 2, &[1]), 2);
    assert_eq!(register(&mut server.store, &other, 9, &[]), 1);
    let proven = |store: &Store, name, proof| {
        store
            .proven(name, &[proof; 32])
            .unwrap()
            .map(|generation| generation.0)
    };
    let kept = server.after_crash().store;
    assert_eq!(proven(&kept, &name, 1), Some(1));
    assert_eq!(proven(&kept, &name, 2), Some(2));
    assert_eq!(proven(&kept, &name, 9), None, "another creator's");
    drop(kept);
    // The first is let go, and its proof with it.
    assert_eq!(register(&mut server.store, &name, 3, &[2]), 3);
    let kept = server.after_crash().store;
    assert_eq!(proven(&kept, &name, 1), None);
    assert_eq!(proven(&kept, &name, 2), Some(2));
    assert_eq!(proven(&kept, &other, 9), Some(1));
}

#[test]
fn a_lost_counter_goes_past_every_generation_still_named() {
    let server = busy();
    let path = server.path();
    let (_dir, _, now) = server.stop();
    raw(&path).execute("DELETE FROM creators", []).unwrap();
    let mut opened = Store::open(&path, now).unwrap();
    assert!(opened.mended);
    let name: CreatorName = LOCAL.parse().unwrap();
    // The busy host's runs are of generation 3, and later ones may have been
    // given out.
    let next = register(&mut opened.store, &name, 1, &[]);
    assert!(next > 1_000_000, "{next}");
}

#[test]
fn a_creator_is_known_by_its_first_block() {
    let mut server = Server::new();
    let name: CreatorName = "acme.unseen".parse().unwrap();
    let work = server.session("work", SessionLifetime::Persistent);
    server.host.register("acme.unseen", 3);
    let mut new = plain();
    new.made_by.creator = name.clone();
    // Opening the store again would raise it to what the run says.
    server.check = false;
    server.ok(open(new, new_tab(work)));
    let creator = server.store.creator(&name).unwrap().unwrap();
    assert_eq!(
        creator.generation,
        CreatorGeneration(0),
        "it never registered"
    );
}

#[test]
fn a_lost_counter_goes_past_the_runs_of_blocks_that_are_gone() {
    let mut server = Server::new();
    server.check = false;
    let name: CreatorName = LOCAL.parse().unwrap();
    let work = server.session("work", SessionLifetime::Persistent);
    let block = server.block(plain(), new_tab(work));
    let mut run = server.host.model.block(block).unwrap().run.clone().unwrap();
    run.generation = CreatorGeneration(1 << 40);
    let mut closed = server.host.ok(close(CloseTarget::Block(block), 0));
    closed.transition.deltas.push(Delta::PastRun(block, run));
    server.commit(&closed.transition);
    let path = server.path();
    let (_dir, _, now) = server.stop();
    raw(&path)
        .execute("UPDATE creators SET seen_at = 0", [])
        .unwrap();
    let mut opened = Store::open(&path, now).unwrap();
    assert!(register(&mut opened.store, &name, 1, &[]) > 1 << 40);
}
