//! What a client asks and what it hears of it.

use std::collections::BTreeMap;

use phux_core::block::{
    Applied, BlockKey, Caller, CreatorGeneration, Facts, FlavorRef, Reach, Refusal, apply,
};
use phux_core::block::{Broken, HostKey, Record, Rule};
use phux_core::{Stamp, Verb};
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::Failure;
use phux_protocol::wire::frame::ErrorCode;
use phux_server::edge2::{Asked, No, Unfit, Viewer, applied};
use sha2::{Digest, Sha256};

use crate::host::{FACTS, Host, Keys, SERVER, creator, is_shared, new_block, session};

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

fn read(host: &Host, op: &wire::Op, options: Vec<wire::Opaque>) -> Result<Asked, Unfit> {
    let caller = Caller::server();
    let here = host.model.host();
    Asked::read(OPERATION, op, options, &caller, here, &|_: &FlavorRef| {
        Some(FACTS)
    })
}

/// Ask as someone who may do all but what `may` forbids.
fn carry_out(
    host: &mut Host,
    asked: &Asked,
    may: &dyn Fn(Verb, &Record) -> bool,
) -> Result<Applied, Refusal> {
    let creators = [(creator(), [CreatorGeneration(1)].into())];
    let creators: BTreeMap<_, _> = creators.into();
    let given = asked.given(SERVER, &creators, may);
    assert!(!given.line1);
    let caller = Caller::server();
    let done = apply(
        &host.model,
        &asked.command,
        &given,
        &caller,
        Stamp(5),
        &mut Keys(900),
    )?;
    host.model.commit(&done.transition);
    Ok(done)
}

#[test]
fn a_request_is_carried_out_once_and_answered_twice() {
    let mut host = Host::new();
    let asked = read(&host, &open(&host, b"one"), vec![options(b"one")]).unwrap();
    let first = carry_out(&mut host, &asked, &|_, _| true).unwrap();
    let block = host.model.blocks().next().unwrap();
    assert_eq!(block.facts.known, FACTS);
    let said = applied(&first, &host.model, &Viewer::owner());
    assert_eq!(said.operation, OPERATION);
    assert!(!said.again);
    let made = &said.blocks[0];
    assert_eq!(made.block.block.as_bytes(), block.key.as_bytes());
    assert_eq!(made.block.host.as_bytes(), host.model.host().as_bytes());
    assert_eq!(made.run.unwrap().0, block.run.as_ref().unwrap().id.0);
    let intake = host.model.session(host.model.intake()).unwrap();
    assert_eq!(said.views[0].view, intake.view);
    let nobody = Viewer::only(&|_| false, &|_| false);
    assert_eq!(applied(&first, &host.model, &nobody).views.len(), 0);

    let again = carry_out(&mut host, &asked, &|_, _| true).unwrap();
    let again = applied(&again, &host.model, &Viewer::owner());
    assert!(again.again);
    assert_eq!(again.blocks, said.blocks);
    assert_eq!(host.model.blocks().count(), 1);
}

#[test]
fn options_that_are_not_the_ones_named_are_refused() {
    let host = Host::new();
    let op = open(&host, b"one");
    let unfit = |came| read(&host, &op, came).unwrap_err();
    assert_eq!(unfit(vec![]), Unfit::Options { needs: 1, came: 0 });
    let two = vec![options(b"one"), options(b"one")];
    assert_eq!(unfit(two), Unfit::Options { needs: 1, came: 2 });
    let other = unfit(vec![options(b"two")]);
    assert_eq!(other, Unfit::Digest(1));
    assert_eq!(No::from(&other).refusal.reason, "wrong_digest");
    let rename = wire::Op::TabRename {
        tab: wire::TabKey::from_bytes([1; 16]),
        name: None,
    };
    let extra = read(&host, &rename, vec![options(b"one")]).unwrap_err();
    assert_eq!(extra, Unfit::Options { needs: 0, came: 1 });
}

/// This host can only guess what a flavor is on another one.
#[test]
fn what_runs_elsewhere_has_no_facts_from_here() {
    let host = Host::new();
    let wire::Op::Open { block, at, .. } = open(&host, b"one") else {
        unreachable!()
    };
    let facts = |on: HostKey| {
        let op = wire::Op::Open {
            block: block.clone(),
            at: at.clone(),
            on: Some(wire::HostKey::from_bytes(*on.as_bytes())),
        };
        let asked = read(&host, &op, vec![options(b"one")]).unwrap();
        let creators = BTreeMap::new();
        asked.given(SERVER, &creators, &|_, _| true).filled[0].facts
    };
    assert_eq!(facts(HostKey::from_bytes([3; 16])), Facts::UNSEEN);
    assert_eq!(facts(host.model.host()), FACTS);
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
    let guests = of_block[1..].iter().map(|why| (why, &guest));
    let strangers = of_block[1..].iter().chain(&of_session);
    for (why, viewer) in guests.chain(strangers.map(|why| (why, &stranger))) {
        let no = refused(&host, why, viewer);
        assert!(!names(&no), "{no:?}");
        assert!(names(&refused(&host, why, &Viewer::owner())), "{why:?}");
    }
    // It named that one itself, and hears what it would if there were none.
    let absent = BlockKey::from_bytes([0x55; 16]);
    let real = refused(&host, &of_block[0], &guest);
    let none = refused(&host, &Refusal::NotFound(Record::Block(absent)), &guest);
    assert_eq!(real.code, ErrorCode::NotFound);
    let swap = |text: String| text.replace(&hidden.to_string(), &absent.to_string());
    let bytes = |key: BlockKey| format!("{:?}", wire::BlockKey::from_bytes(*key.as_bytes()));
    assert_eq!(swap(real.message), none.message);
    let real = format!("{:?}", real.refusal);
    let real = real.replace(&bytes(hidden), &bytes(absent));
    assert_eq!(swap(real), format!("{:?}", none.refusal));
    // What it may see is named.
    let no = refused(&host, &Refusal::StillRunning(open), &guest);
    assert_eq!(no.refusal.blocks[0].block.as_bytes(), open.as_bytes());
}
