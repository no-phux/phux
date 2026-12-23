//! Registrations: no generation is given twice, whatever happens.

use std::collections::BTreeSet;

use phux_core::block::{CloseTarget, CreatorGeneration, CreatorName, Delta};
use phux_core::{SessionLifetime, Stamp};
use phux_server::org_store::v2::{IDLE_LINES, Registration, Store};

use crate::host::{LOCAL, close, new_tab, open};
use crate::server::{Server, busy, plain};
use crate::support::raw;

/// The registrations that were given one proof.
pub fn line(store: &Store, name: &CreatorName, hash: [u8; 32]) -> Vec<u64> {
    let all = store.registrations(name).unwrap().into_iter();
    let line = all.filter(|(_, proof)| *proof == hash);
    line.map(|(generation, _)| generation.0).collect()
}

fn register(store: &mut Store, name: &CreatorName, proof: u8, held: &[u8]) -> u64 {
    let held: BTreeSet<_> = held.iter().map(|proof| [*proof; 32]).collect();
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
    let proven = |store: &Store, name, proof| line(store, name, [proof; 32]);
    let kept = server.after_crash().store;
    assert_eq!(proven(&kept, &name, 1), [1]);
    assert_eq!(proven(&kept, &name, 2), [2]);
    assert!(proven(&kept, &name, 9).is_empty(), "another creator's");
    drop(kept);
    // The first line goes on, and its newest registration speaks for it.
    assert_eq!(register(&mut server.store, &name, 1, &[1]), 3);
    assert_eq!(register(&mut server.store, &name, 1, &[1]), 4);
    let kept = server.after_crash().store;
    assert_eq!(proven(&kept, &name, 1), [4]);
    // Nothing depends on the second, and its proof still counts.
    assert_eq!(proven(&kept, &name, 2), [2]);
    drop(kept);
    assert_eq!(register(&mut server.store, &name, 1, &[]), 5);
    let kept = server.after_crash().store;
    assert_eq!(proven(&kept, &name, 1), [5]);
    assert_eq!(proven(&kept, &other, 9), [1]);
}

#[test]
fn a_cancelled_proof_is_worth_nothing() {
    let mut server = Server::new();
    let name: CreatorName = "acme.board".parse().unwrap();
    let other: CreatorName = "acme.other".parse().unwrap();
    register(&mut server.store, &name, 1, &[]);
    register(&mut server.store, &name, 2, &[1]);
    register(&mut server.store, &other, 1, &[]);
    server.store.cancel_proofs(&name).unwrap();
    let mut kept = server.after_crash().store;
    for proof in [1, 2] {
        assert!(line(&kept, &name, [proof; 32]).is_empty());
    }
    assert_eq!(line(&kept, &other, [1; 32]).len(), 1);
    assert_eq!(register(&mut kept, &name, 3, &[]), 3, "no number twice");
}

/// It never shows its proof, so every registration starts a line.
#[test]
fn forgotten_proofs_do_not_pile_up() {
    let mut server = Server::new();
    let name: CreatorName = "acme.forgets".parse().unwrap();
    let hash = |n: usize| {
        let mut hash = [0; 32];
        hash[..8].copy_from_slice(&n.to_be_bytes());
        hash
    };
    let most = IDLE_LINES + 5;
    for n in 1..=most {
        let asked = Registration {
            creator: &name,
            declaration: "{}",
            proof_hash: hash(n),
            // A run depends on the first.
            held: &[hash(1)].into(),
        };
        server.store.register(&asked, Stamp(5)).unwrap();
    }
    let kept = |n| !line(&server.store, &name, hash(n)).is_empty();
    assert!(kept(1) && kept(most) && kept(most - IDLE_LINES));
    assert!(!kept(2) && !kept(most - IDLE_LINES - 1));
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
    closed
        .transition
        .deltas
        .push(Delta::PastRun(block, run.into()));
    server.commit(&closed.transition);
    let path = server.path();
    let (_dir, _, now) = server.stop();
    raw(&path)
        .execute("UPDATE creators SET seen_at = 0", [])
        .unwrap();
    let mut opened = Store::open(&path, now).unwrap();
    assert!(register(&mut opened.store, &name, 1, &[]) > 1 << 40);
}
