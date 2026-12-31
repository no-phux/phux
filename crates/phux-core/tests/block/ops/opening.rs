//! Opening blocks, alone and by the tab.

use phux_core::block::{
    ActsFor, Axis, BlockRef, Caller, Claim, CloseTarget, Evidence, Home, LayoutNode, NewBlock,
    NewTab, Notices, Op, Open, Parent, Party, PlaceAt, Record, Refusal, Role, Share, Side,
};
use phux_core::{Attrs, SessionLifetime, Verb};

use super::host::{
    Host, LOCAL, beside, close, detached, from_block, new_block, new_tab, open, owner, stack_of,
};
use crate::support::{FAR, HOST, INTAKE, block_key, block_mut, leaf, load, row, rows, tab_key};

#[test]
fn a_tab_opens_whole_or_not_at_all() {
    let mut host = Host::new();
    let session = host.work();
    let named = |name: &str| NewBlock {
        name: Some(name.to_owned()),
        ..new_block(LOCAL)
    };
    let layout = LayoutNode::split(
        Axis::Column,
        Share::new(2000).unwrap(),
        stack_of(vec![named("a"), named("b")], 1),
        stack_of(vec![named("c")], 0),
    );
    let tab = NewTab {
        name: Some("all".to_owned()),
        locked: true,
        layout,
    };
    let opened = host.ok(Op::TabOpen {
        session,
        index: Some(0),
        tab: tab.clone(),
    });
    let label =
        |key: &phux_core::block::Opened| host.model.block(key.block).unwrap().name.clone().unwrap();
    assert_eq!(
        opened.reply.blocks.iter().map(label).collect::<Vec<_>>(),
        ["a", "b", "c"]
    );
    let made = host.model.tab(opened.reply.tabs[0]).unwrap();
    assert!(made.locked);
    assert_eq!(
        made.layout.leaves()[0].default_front(),
        opened.reply.blocks[1].block
    );
    assert_eq!(opened.effects.len(), 3);

    let before = host.model.clone();
    let mut bad = tab;
    if let LayoutNode::Split(split) = &mut bad.layout {
        split.second = stack_of(vec![named(" ")], 0);
    }
    assert!(matches!(
        host.refused(Op::TabOpen {
            session,
            index: None,
            tab: bad.clone()
        }),
        Refusal::Breaks(_)
    ));
    for (blocks, front) in [(vec![], 0), (vec![named("c")], 1)] {
        bad.layout = stack_of(blocks, front);
        let op = Op::TabOpen {
            session,
            index: None,
            tab: bad.clone(),
        };
        assert!(matches!(host.refused(op), Refusal::Layout(_)));
    }
    assert_eq!(host.model, before);
}

/// It says what is heard of it from its first record on, and takes that from
/// its session where the request says nothing.
#[test]
fn a_block_is_quiet_from_its_start() {
    let mut host = Host::new();
    let session = host.work();
    let there = host.block(new_tab(session));
    let quiet = |notices| NewBlock {
        notices,
        ..new_block(LOCAL)
    };
    let heard = |host: &Host, key| host.model.block(key).unwrap().notices.known().copied();
    let off = host.open(quiet(Some(Notices::Off)), new_tab(session));
    assert_eq!(heard(&host, off), Some(Notices::Off));

    let quieter = host.ok(Op::SessionNotices {
        session,
        notices: Notices::UnreadOnly,
    });
    assert_eq!(heard(&host, there), Some(Notices::On));
    let later = host.open(quiet(None), beside(there, Side::Left));
    assert_eq!(heard(&host, later), Some(Notices::UnreadOnly));
    let loud = host.open(quiet(Some(Notices::On)), new_tab(session));
    assert_eq!(heard(&host, loud), Some(Notices::On));

    host.ok(Op::Undo {
        original: quieter.operation,
    });
    let after = host.open(quiet(None), new_tab(session));
    assert_eq!(heard(&host, after), Some(Notices::On));

    // As for one that is there: who may only open blocks does not decide it.
    let on = Record::Session(session);
    host.forbidden.push((Verb::Organize, on.clone()));
    let refused = host.refused(open(quiet(Some(Notices::Off)), new_tab(session)));
    let bound_to = None;
    let verb = Verb::Organize;
    assert_eq!(refused, Refusal::Unauthorized { verb, on, bound_to });
    host.open(quiet(None), new_tab(session));
}

#[test]
fn every_side_of_a_block_can_be_opened() {
    for (side, order) in [
        (Side::Left, true),
        (Side::Above, true),
        (Side::Right, false),
        (Side::Below, false),
    ] {
        let mut host = Host::new();
        let session = host.work();
        let a = host.block(new_tab(session));
        let hidden = host.block(PlaceAt::Stack { with: a });
        let new = host.block(beside(hidden, side));
        let tab = host.tab(a);
        let first = host.model.tab(tab).unwrap().blocks().next().unwrap();
        assert_eq!(first == new, order, "{side:?}");
        let found = host.model.neighbors(hidden, side).unwrap();
        assert_eq!(found, [phux_core::block::Stack::from(new)]);
    }
}

#[test]
fn a_block_records_who_opened_it_and_for_whom() {
    let mut host = Host::new();
    let session = host.work();
    let lead = host.block(new_tab(session));
    let person = owner().attribution().party;
    let acts = |host: &Host, key| match host.model.block(key).unwrap().acts_for.known() {
        Some(ActsFor::One(who)) => (who.party.clone(), who.evidence.clone()),
        other => panic!("{other:?}"),
    };
    assert_eq!(acts(&host, lead).0, person);
    let caller = from_block(lead);
    let helper = host
        .try_as(&caller, open(new_block(LOCAL), detached(session)))
        .unwrap();
    let helper = helper.reply.blocks[0].block;
    let block = host.model.block(helper).unwrap();
    assert_eq!(block.started_by.party, caller.attribution().party);
    assert_eq!(
        acts(&host, helper).0,
        person,
        "the lead's work is a person's"
    );

    // It may name itself or what it started, and nobody else. What is
    // stored is what phux knows, not what was claimed.
    let claim = |party: Party| {
        let label = Some("someone else".to_owned());
        let acts_for = Some(Role::One(Claim { party, label }));
        open(
            NewBlock {
                acts_for,
                ..new_block(LOCAL)
            },
            detached(session),
        )
    };
    let here = |block| Party::Block(BlockRef { host: HOST, block });
    for allowed in [lead, helper] {
        let opened = host.try_as(&caller, claim(here(allowed))).unwrap();
        let (who, evidence) = acts(&host, opened.reply.blocks[0].block);
        assert_eq!(
            (who, evidence),
            (here(allowed).into(), Evidence::Issued.into())
        );
    }
    let stranger = host.block(new_tab(session));
    for refused in [here(stranger), Party::Unknown] {
        assert!(matches!(
            host.try_as(&caller, claim(refused)),
            Err(Refusal::Invalid(_))
        ));
    }
}

/// A parent that somebody names is kept as said, not as known, and only where
/// they may arrange the parent.
#[test]
fn a_new_block_counts_as_started_by_the_parent_it_names() {
    let mut host = Host::new();
    let session = host.work();
    let lead = host.block(new_tab(session));
    let other = host.block(new_tab(session));
    let child = |parent| {
        let parent = Some(parent);
        open(
            NewBlock {
                parent,
                ..new_block(LOCAL)
            },
            new_tab(session),
        )
    };
    let started_by = |host: &mut Host, caller: &Caller, parent| {
        let made = host.try_as(caller, child(parent)).unwrap();
        let block = host.model.block(made.reply.blocks[0].block).unwrap();
        block.started_by.known.clone()
    };
    let is = |block| Open::from(Party::Block(BlockRef { host: HOST, block }));

    let said = started_by(&mut host, &owner(), Parent::Block(lead));
    assert_eq!(said.party, is(lead));
    assert_eq!(said.evidence, Evidence::Unconfirmed.into());
    let caller = from_block(lead);
    let known = started_by(&mut host, &caller, Parent::Block(lead));
    assert_eq!(known, caller.attribution(), "it is the caller itself");
    let said = started_by(&mut host, &caller, Parent::Block(other));
    assert_eq!(said.party, is(other));
    let nobody = started_by(&mut host, &caller, Parent::Nobody);
    assert_eq!(nobody.party, owner().attribution().party);

    host.forbidden = vec![(Verb::Organize, Record::Block(lead))];
    let refused = host.refused(child(Parent::Block(lead)));
    assert!(
        matches!(refused, Refusal::Unauthorized { .. }),
        "{refused:?}"
    );
    host.forbidden.clear();
    host.ok(close(CloseTarget::Block(lead), 0));
    host.refused(child(Parent::Block(lead)));
}

#[test]
fn a_number_is_never_given_twice() {
    let mut host = Host::new();
    let session = host.work();
    let first = host.block(new_tab(session));
    let second = host.block(new_tab(session));
    let last = host.alias(second);
    assert!(host.alias(first) < last);
    host.ok(close(CloseTarget::Block(second), 0));
    let third = host.block(new_tab(session));
    assert!(host.alias(third) > last);
}

#[test]
fn opening_needs_permission_where_it_opens() {
    let mut host = Host::new();
    let session = host.work();
    let at = Record::Session(session);
    host.forbidden = vec![(Verb::Create, at.clone()), (Verb::Create, Record::Host)];
    let layout = stack_of(vec![new_block(LOCAL)], 0);
    let tab = NewTab {
        name: None,
        locked: false,
        layout,
    };
    let refused = |on| Refusal::Unauthorized {
        verb: Verb::Create,
        on,
        bound_to: None,
    };
    assert_eq!(
        host.refused(open(new_block(LOCAL), new_tab(session))),
        refused(at.clone())
    );
    assert_eq!(
        host.refused(Op::TabOpen {
            session,
            index: None,
            tab
        }),
        refused(at)
    );
    let create = Op::SessionCreate {
        name: "more".to_owned(),
        lifetime: SessionLifetime::Persistent,
        attrs: Attrs::default(),
        tabs: Vec::new(),
    };
    assert_eq!(host.refused(create), refused(Record::Host));
}

#[test]
fn a_key_from_somewhere_else_is_only_for_another_host() {
    let mut host = Host::new();
    let session = host.work();
    let key = Some(block_key(0xfe));
    let try_on = |host: &mut Host, new: NewBlock, on| {
        host.refused(Op::Open {
            block: Box::new(new),
            at: new_tab(session),
            on,
        })
    };
    let keyed = NewBlock {
        key,
        ..new_block(LOCAL)
    };
    assert!(matches!(
        try_on(&mut host, keyed.clone(), None),
        Refusal::Invalid(_)
    ));
    assert!(matches!(
        try_on(&mut host, new_block(LOCAL), Some(HOST)),
        Refusal::Invalid(_)
    ));
    let keyless = NewBlock {
        borrow: true,
        ..new_block(LOCAL)
    };
    assert!(matches!(
        try_on(&mut host, keyless, Some(FAR)),
        Refusal::Invalid(_)
    ));
    let relayed = phux_core::block::Caller {
        evidence: Evidence::Relayed { by: FAR },
        ..owner()
    };
    host.try_as(&relayed, open(keyed.clone(), detached(INTAKE)))
        .unwrap();
    let again = host
        .try_as(&relayed, open(keyed, detached(INTAKE)))
        .unwrap_err();
    assert_eq!(again, Refusal::AlreadyHere(block_key(0xfe)));
}

#[test]
fn an_unmatched_block_gives_its_exact_spot_to_the_one_it_was() {
    for placed in [true, false] {
        let mut rows = rows(vec![row(3000, leaf(1), leaf(2))], &[3]);
        let old = if placed { 1 } else { 3 };
        block_mut(&mut rows, old).home = Home::Unmatched {
            host_name: "far".to_owned(),
            old_id: 7,
        };
        let mut host = Host::new();
        host.model = load(rows);
        let before = host.model.clone();
        let key = block_key(0xfa);
        let found = NewBlock {
            key: Some(key),
            borrow: true,
            ..new_block(LOCAL)
        };
        let at = PlaceAt::InsteadOf {
            block: block_key(old),
        };
        host.ok(Op::Open {
            block: Box::new(found),
            at,
            on: Some(FAR),
        });
        assert!(host.model.block(block_key(old)).is_none());
        if placed {
            let mut expected = before.tab(tab_key(1)).unwrap().layout.clone();
            expected.replace(block_key(1), key).unwrap();
            assert_eq!(host.model.tab(tab_key(1)).unwrap().layout, expected);
        } else {
            let was = &before.block(block_key(3)).unwrap().detached;
            assert_eq!(host.model.block(key).unwrap().detached, *was);
        }
        let at = PlaceAt::InsteadOf {
            block: block_key(2),
        };
        assert!(matches!(
            host.refused(open(new_block(LOCAL), at)),
            Refusal::Invalid(_)
        ));
    }
}

#[test]
fn a_key_that_was_a_block_here_stays_that_block() {
    let mut host = Host::new();
    let session = host.work();
    let talk = NewBlock {
        external: Some("talk".parse().unwrap()),
        ..new_block(LOCAL)
    };
    let key = host.open(talk, new_tab(session));
    host.ok(close(CloseTarget::Block(key), 0));
    let borrowed = NewBlock {
        key: Some(key),
        borrow: true,
        ..new_block(LOCAL)
    };
    let borrowed = Op::Open {
        block: Box::new(borrowed),
        at: new_tab(session),
        on: Some(FAR),
    };
    assert!(matches!(host.refused(borrowed), Refusal::Invalid(_)));
}
