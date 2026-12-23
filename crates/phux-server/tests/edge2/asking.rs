//! What a client asks and what it hears of it.

use std::collections::BTreeMap;

use phux_core::block::{
    BlockKey, Broken, Caller, Facts, FlavorRef, HostKey, Op, Reach, Record, Refusal, Rule,
};
use phux_core::{Attrs, SessionKey, SessionLifetime, Stamp, Verb};
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::Failure;
use phux_server::edge2::{Asked, Ground, No, NotDone, Unfit, Viewer};
use sha2::{Digest, Sha256};

use crate::host::{FACTS, Host, Keys, SERVER, is_shared, new_block, new_tab, session};

const OPERATION: wire::OperationId = wire::OperationId::from_bytes([7; 16]);

fn options(bytes: &'static [u8]) -> wire::Opaque {
    wire::Opaque::new("acme.board/1", bytes)
}

/// An `Open` as a client would write it, with the digest of `bytes`.
fn open(host: &Host, bytes: &[u8]) -> wire::Op {
    let mut block = new_block(Some("asked"), Reach::Granted, None);
    block.options_digest = Sha256::digest(bytes).into();
    let session = host.model.intake();
    let op = phux_core::block::Op::Open {
        block: Box::new(block),
        at: phux_core::block::PlaceAt::NewTab {
            session,
            index: None,
            name: None,
        },
        on: None,
    };
    serde_json::from_value(serde_json::to_value(op).unwrap()).unwrap()
}

/// Carry out a request with these options, for someone from whom nothing is
/// hidden, and say why it was not fit.
fn unfit(host: &Host, op: &wire::Op, options: Vec<wire::Opaque>) -> Unfit {
    let (creators, caller, viewer) = (BTreeMap::new(), Caller::server(), Viewer::owner());
    let ground = Ground {
        model: &host.model,
        server: SERVER,
        creators: &creators,
        declared: &|_: &FlavorRef| Some(FACTS),
        caller: &caller,
        viewer: &viewer,
        may: &|_, _| true,
    };
    let fresh = &mut Keys(900);
    match Asked::carry_out(OPERATION, op, options, &ground, Stamp(5), fresh) {
        Err(NotDone::Unfit(why)) => why,
        other => panic!("{other:?}"),
    }
}

fn as_wire(op: &Op) -> wire::Op {
    serde_json::from_value(serde_json::to_value(op).unwrap()).unwrap()
}

const fn anything(_: Verb, _: &Record) -> bool {
    true
}

#[test]
fn a_request_is_carried_out_once_and_answered_twice() {
    let mut host = Host::new();
    let op = open(&host, b"");
    let operation = host.operation();
    let owner = Viewer::owner();
    let said = host.send(operation, &op, &owner, &anything).unwrap();
    let block = host.model.blocks().next().unwrap();
    assert_eq!(block.facts.known, FACTS);
    assert_eq!(said.operation.as_bytes(), operation.as_bytes());
    assert!(!said.again);
    let made = &said.blocks[0];
    assert_eq!(made.block.block.as_bytes(), block.key.as_bytes());
    assert_eq!(made.block.host.as_bytes(), host.model.host().as_bytes());
    let run = block.run.as_ref().unwrap().id;
    assert_eq!(made.run.unwrap().0, run.0);
    let intake = host.model.session(host.model.intake()).unwrap();
    assert_eq!(said.views[0].view, intake.view);

    let again = host.send(operation, &op, &owner, &anything).unwrap();
    assert!(again.again);
    assert_eq!(again.blocks[0].block, said.blocks[0].block);
    // Which run is another's by now is not this answer's to say.
    assert_eq!(again.blocks[0].run, None);
    assert_eq!(host.model.blocks().count(), 1);
}

/// It was done, so nobody may be told that nothing happened.
#[test]
fn a_retry_never_hears_that_nothing_happened() {
    let mut host = Host::new();
    let op = open(&host, b"");
    let guest = Viewer::only(&|_| true, &is_shared);
    let operation = host.operation();
    let said = host.send(operation, &op, &guest, &anything).unwrap();
    let block = BlockKey::from_bytes(*said.blocks[0].block.block.as_bytes());
    let reach = Reach::OwnerOnly;
    host.ask(Op::SetReach { block, reach }).unwrap();
    let hidden = host.send(operation, &op, &guest, &anything).unwrap_err();
    assert_eq!(hidden.outcome, Failure::Unknown);
    // Its creator says "not shared": the name goes from the first answer,
    // and the same request looks like another one.
    let why = phux_core::block::Withdrawn::NotShared;
    host.ask(Op::Withdraw { block, why }).unwrap();
    let again = host.send(operation, &op, &guest, &anything);
    let outcome = again.map(|again| again.again).map_err(|no| no.outcome);
    assert!(
        matches!(outcome, Ok(true) | Err(Failure::Unknown)),
        "{outcome:?}"
    );
    let other = as_wire(&Op::SessionRename {
        session: host.model.intake(),
        name: "x".to_owned(),
    });
    let reused = host.send(operation, &other, &guest, &anything).unwrap_err();
    assert_eq!(reused.outcome, Failure::Unknown);
    assert_eq!(No::used().outcome, Failure::Unknown);
    assert_eq!(host.model.blocks().count(), 0);
}

/// Looking for a session by its name must not find a hidden one.
#[test]
fn a_hidden_session_is_not_found_by_its_name() {
    let mut host = Host::new();
    let (key, _) = session(&mut host, "secret", &[Reach::Granted]);
    let not_it = |session: SessionKey| session != key;
    let guest = Viewer::only(&not_it, &is_shared);
    let create = |ensure: bool| {
        let name = "secret".to_owned();
        let (lifetime, attrs) = (SessionLifetime::Persistent, Attrs::default());
        let tabs = vec![new_tab("main", vec![new_block(None, Reach::Granted, None)])];
        as_wire(&if ensure {
            Op::SessionEnsure {
                name,
                lifetime,
                attrs,
                tabs,
            }
        } else {
            Op::SessionCreate {
                name,
                lifetime,
                attrs,
                tabs,
            }
        })
    };
    let [found, taken] = [true, false].map(|ensure| {
        let operation = host.operation();
        host.send(operation, &create(ensure), &guest, &anything)
            .unwrap_err()
    });
    assert_eq!(found, taken);
    assert_eq!(found.refusal.reason, "name_taken");
    assert!(!format!("{found:?}").contains(&key.to_string()));
}

#[test]
fn options_that_are_not_the_ones_named_are_refused() {
    let host = Host::new();
    let op = open(&host, b"one");
    let unfit_with = |came| unfit(&host, &op, came);
    assert_eq!(unfit_with(vec![]), Unfit::Options { needs: 1, came: 0 });
    let two = vec![options(b"one"), options(b"one")];
    assert_eq!(unfit_with(two), Unfit::Options { needs: 1, came: 2 });
    let other = unfit_with(vec![options(b"two")]);
    assert_eq!(other, Unfit::Digest(1));
    assert_eq!(No::from(&other).refusal.reason, "wrong_digest");
    let rename = wire::Op::TabRename {
        tab: wire::TabKey::from_bytes([1; 16]),
        name: None,
    };
    let extra = unfit(&host, &rename, vec![options(b"one")]);
    assert_eq!(extra, Unfit::Options { needs: 0, came: 1 });
}

/// This host can only guess what a flavor is on another one.
#[test]
fn what_runs_elsewhere_has_no_facts_from_here() {
    let mut host = Host::new();
    let mut facts = |on: Option<HostKey>| {
        let wire::Op::Open { block, at, .. } = open(&host, b"") else {
            unreachable!()
        };
        let on = on.map(|on| wire::HostKey::from_bytes(*on.as_bytes()));
        let op = wire::Op::Open { block, at, on };
        let operation = host.operation();
        let said = host.send(operation, &op, &Viewer::owner(), &anything);
        let block = said.unwrap().blocks[0].block.block;
        let block = BlockKey::from_bytes(*block.as_bytes());
        host.model.block(block).unwrap().facts.known
    };
    assert_eq!(facts(Some(HostKey::from_bytes([3; 16]))), Facts::UNSEEN);
    assert_eq!(facts(None), FACTS);
}

#[test]
fn an_error_says_that_nothing_happened_and_to_which_request() {
    let host = Host::new();
    let why = Refusal::TooEarly(Stamp(900));
    let no = No::refused(&why, &host.model, &Viewer::owner(), Stamp(400));
    let failed = no.failed(Some(3), Some(OPERATION));
    assert_eq!(failed.request_id, Some(3));
    assert_eq!(failed.operation, Some(OPERATION));
    assert_eq!(failed.outcome, Some(Failure::Refused));
    let refusal = failed.refusal.unwrap();
    assert_eq!(refusal.reason, "too_early");
    assert_eq!(refusal.again_in_ms, Some(500));
}

fn refused(host: &Host, why: &Refusal, viewer: &Viewer<'_>) -> No {
    No::refused(why, &host.model, viewer, Stamp(1))
}

/// A refusal must not tell of what a read would hide.
#[test]
fn a_refusal_names_nothing_its_reader_can_not_see() {
    let mut host = Host::new();
    let (key, blocks) = session(&mut host, "half", &[Reach::Granted, Reach::OwnerOnly]);
    let [open, hidden] = blocks[..] else {
        unreachable!()
    };
    let tab = host.model.tab_of(hidden).unwrap().key;
    let not_allowed = |on, bound_to| Refusal::Unauthorized {
        verb: Verb::Terminate,
        on: Record::Block(on),
        bound_to,
    };
    let broken = |record, rule| Refusal::Breaks(Broken { record, rule });
    let bound = Refusal::Bound {
        block: open,
        to: hidden,
    };
    let of_block = [
        not_allowed(hidden, None),
        not_allowed(hidden, Some(open)),
        not_allowed(open, Some(hidden)),
        Refusal::StillRunning(hidden),
        bound,
        broken(Record::Block(hidden), Rule::StoredTwice),
        broken(Record::Block(open), Rule::BoundApart(hidden)),
        Refusal::Layout(phux_core::block::LayoutError::NoDivider(open, hidden)),
    ];
    let of_session = [
        Refusal::NameTaken(key),
        Refusal::TabLocked(tab),
        broken(Record::Host, Rule::NameTaken(key)),
        broken(Record::Host, Rule::PlacedTwice(tab)),
    ];
    let guest = Viewer::only(&|_| true, &is_shared);
    let stranger = Viewer::only(&|_| false, &is_shared);
    let secret = [hidden.to_string(), key.to_string(), tab.to_string()];
    let names = |no: &No| {
        let told = format!("{no:?}");
        secret.iter().any(|word| told.contains(word))
    };
    let guests = of_block.iter().map(|why| (why, &guest));
    let strangers = of_block.iter().chain(&of_session);
    for (why, viewer) in guests.chain(strangers.map(|why| (why, &stranger))) {
        let no = refused(&host, why, viewer);
        assert!(!names(&no), "{no:?}");
        assert!(names(&refused(&host, why, &Viewer::owner())), "{why:?}");
    }
    // What it may see is named.
    let no = refused(&host, &Refusal::StillRunning(open), &guest);
    assert_eq!(no.refusal.blocks[0].block.as_bytes(), open.as_bytes());
}
