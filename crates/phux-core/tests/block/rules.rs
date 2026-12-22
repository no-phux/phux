//! Every rule a stored record can break, one broken record at a time.

use std::collections::BTreeSet;

use phux_core::block::{
    Alias, Broken, CloseTarget, CreatorGeneration, Evidence, External, Extra, Home, HostKey,
    MAX_LAYOUT_DEPTH, Model, Owed, Party, PendingClose, Record, Rows, Rule, Run, RunId, RunState,
    Why,
};
use phux_core::{InstanceId, OperationId, Revision, SessionLifetime, Stamp};

use crate::support::{
    FAR, HOST, INTAKE, acts_for, block, block_key, block_mut, detached, leaf, load, party, row,
    rows, session, session_key, tab, tab_key,
};

/// Tab 1 holds blocks 1 and 2, tab 2 holds block 3, and block 4 is
/// detached. Every rule holds.
fn sound() -> Rows {
    rows(vec![row(5000, leaf(1), leaf(2)), leaf(3)], &[4])
}

fn broken(change: impl FnOnce(&mut Rows)) -> Vec<Broken> {
    let mut rows = sound();
    change(&mut rows);
    Model::load(rows).expect_err("a rule is broken")
}

fn external(block: u8) -> External {
    External {
        creator: "acme.board".parse().unwrap(),
        id: "x".parse().unwrap(),
        block: block_key(block),
    }
}

fn close(target: CloseTarget) -> PendingClose {
    PendingClose {
        close: OperationId::from_bytes([5; 16]),
        by: party(Party::Unknown, Evidence::Unconfirmed).into(),
        target,
        until: Stamp(9),
        extra: Extra::new(),
    }
}

const fn owed(host: HostKey) -> Owed {
    Owed {
        host,
        block: block_key(1),
        close: OperationId::from_bytes([5; 16]),
        since: Stamp(1),
        extra: Extra::new(),
    }
}

const fn run(id: RunId) -> Run {
    Run {
        id,
        server: InstanceId::from_bytes([1; 16]),
        generation: CreatorGeneration::FIRST,
        state: RunState::Running,
        started: Stamp(1),
        ended: None,
        outcome: None,
        proc: None,
    }
}

type Case = (Record, Rule, fn(&mut Rows));

const fn a_block(n: u8) -> Record {
    Record::Block(block_key(n))
}

fn host_and_session_cases() -> Vec<Case> {
    let one = Record::Session(session_key(1));
    let two = Record::Session(session_key(2));
    vec![
        (Record::Host, Rule::IntakeMissing(INTAKE), |r| {
            r.sessions.retain(|s| s.key != INTAKE);
        }),
        (Record::Session(INTAKE), Rule::IntakeEphemeral, |r| {
            r.sessions[0].lifetime = SessionLifetime::Ephemeral;
            block_mut(r, 4).session = INTAKE;
        }),
        (two.clone(), Rule::NameTaken(session_key(1)), |r| {
            let mut twin = session(2);
            "session 1".clone_into(&mut twin.name);
            r.sessions.push(twin);
        }),
        (two, Rule::EphemeralEmpty, |r| {
            let mut empty = session(2);
            empty.lifetime = SessionLifetime::Ephemeral;
            r.sessions.push(empty);
        }),
        (one.clone(), Rule::OrdersOtherTab(tab_key(9)), |r| {
            r.sessions[1].tabs.push(tab_key(9));
        }),
        (one, Rule::OrdersTabTwice(tab_key(1)), |r| {
            r.sessions[1].tabs.push(tab_key(1));
        }),
    ]
}

fn tab_cases() -> Vec<Case> {
    let two = Record::Tab(tab_key(2));
    vec![
        (two.clone(), Rule::NotOrdered, |r| {
            r.sessions[1].tabs.pop();
        }),
        (Record::Tab(tab_key(3)), Rule::TooDeep, |r| {
            let mut deep = leaf(10);
            r.blocks.push(block(10));
            for n in (11..).take(MAX_LAYOUT_DEPTH) {
                r.blocks.push(block(n));
                deep = row(5000, leaf(n), deep);
            }
            for block in deep.blocks() {
                block_mut(r, block.as_bytes()[0]).detached = None;
            }
            r.tabs.push(tab(3, deep));
            r.sessions[1].tabs.push(tab_key(3));
        }),
        (two.clone(), Rule::HoldsMissing(block_key(3)), |r| {
            r.blocks.retain(|b| b.key != block_key(3));
        }),
        (two, Rule::HoldsForeign(block_key(3)), |r| {
            block_mut(r, 3).session = INTAKE;
        }),
    ]
}

fn block_cases() -> Vec<Case> {
    vec![
        (a_block(4), Rule::StoredTwice, |r| r.blocks.push(block(4))),
        (a_block(4), Rule::RevisionZero, |r| {
            block_mut(r, 4).revision = Revision::ZERO;
        }),
        (a_block(4), Rule::BadName, |r| {
            block_mut(r, 4).name = Some(" ".to_owned());
        }),
        (a_block(4), Rule::NoSession(session_key(9)), |r| {
            block_mut(r, 4).session = session_key(9);
        }),
        (a_block(1), Rule::PlacedTwice(tab_key(1)), |r| {
            r.tabs[1].layout = row(5000, leaf(3), leaf(1));
        }),
        (a_block(1), Rule::PlacedAndDetached(tab_key(1)), |r| {
            block_mut(r, 1).detached = Some(detached(Why::Hidden).into());
        }),
        (a_block(4), Rule::NoPlace, |r| {
            block_mut(r, 4).detached = None;
        }),
        (a_block(1), Rule::NotPlaceable(tab_key(1)), |r| {
            block_mut(r, 1).facts.placeable = false;
        }),
        (a_block(4), Rule::AliasTaken(block_key(1)), |r| {
            block_mut(r, 4).alias = Alias(1);
        }),
        (a_block(4), Rule::AliasNotSpent(Alias(1000)), |r| {
            block_mut(r, 4).alias = Alias(1000);
        }),
        (a_block(4), Rule::HomeIsHere, |r| {
            block_mut(r, 4).home = Home::On(HOST);
        }),
        (a_block(4), Rule::ActsForLoop, |r| {
            block_mut(r, 4).acts_for = acts_for(4);
        }),
        (a_block(4), Rule::ExternalTaken(block_key(3)), |r| {
            block_mut(r, 3).external = Some(external(3).id);
            block_mut(r, 4).external = Some(external(3).id);
            r.externals.push(external(3));
        }),
        (a_block(4), Rule::ExternalNotRecorded, |r| {
            block_mut(r, 4).external = Some(external(4).id);
        }),
        (a_block(4), Rule::RunZero, |r| {
            block_mut(r, 4).run = Some(run(RunId::ZERO).into());
        }),
    ]
}

fn binding_cases() -> Vec<Case> {
    vec![
        (a_block(4), Rule::Unbound, |r| {
            block_mut(r, 4).facts.needs_binding = true;
        }),
        (a_block(4), Rule::BoundToMissing(block_key(9)), |r| {
            block_mut(r, 4).bound_to = Some(block_key(9));
        }),
        (a_block(4), Rule::BoundToUnfit(block_key(1)), |r| {
            block_mut(r, 1).facts.can_be_bound_to = false;
            block_mut(r, 4).bound_to = Some(block_key(1));
        }),
        (a_block(4), Rule::BoundApart(block_key(1)), |r| {
            block_mut(r, 4).session = INTAKE;
            block_mut(r, 4).bound_to = Some(block_key(1));
        }),
        (a_block(4), Rule::BoundLoop, |r| {
            block_mut(r, 4).bound_to = Some(block_key(4));
        }),
    ]
}

fn other_cases() -> Vec<Case> {
    let closing = Record::Close(OperationId::from_bytes([5; 16]));
    let External { creator, id, .. } = external(3);
    vec![
        (closing.clone(), Rule::ClosesMissing, |r| {
            r.closes.push(close(CloseTarget::Tab(tab_key(9))));
        }),
        (closing, Rule::ClosesIntake, |r| {
            r.closes.push(close(CloseTarget::Session(INTAKE)));
        }),
        (
            Record::Owed {
                host: HOST,
                block: block_key(1),
            },
            Rule::OwedHere,
            |r| r.owed.push(owed(HOST)),
        ),
        (
            Record::External { creator, id },
            Rule::ExternalElsewhere(block_key(3)),
            |r| r.externals.push(external(3)),
        ),
    ]
}

/// A number for each rule. A new rule does not compile until it has one,
/// and [`every_broken_record_is_named`] fails until it has a case.
const fn number(rule: &Rule) -> usize {
    match rule {
        Rule::StoredTwice => 0,
        Rule::RevisionZero => 1,
        Rule::BadName => 2,
        Rule::IntakeMissing(_) => 3,
        Rule::IntakeEphemeral => 4,
        Rule::NameTaken(_) => 5,
        Rule::OrdersOtherTab(_) => 6,
        Rule::OrdersTabTwice(_) => 7,
        Rule::EphemeralEmpty => 8,
        Rule::NoSession(_) => 9,
        Rule::NotOrdered => 10,
        Rule::TooDeep => 11,
        Rule::HoldsMissing(_) => 12,
        Rule::HoldsForeign(_) => 13,
        Rule::PlacedTwice(_) => 14,
        Rule::PlacedAndDetached(_) => 15,
        Rule::NoPlace => 16,
        Rule::NotPlaceable(_) => 17,
        Rule::AliasTaken(_) => 18,
        Rule::AliasNotSpent(_) => 19,
        Rule::HomeIsHere => 20,
        Rule::Unbound => 21,
        Rule::BoundToMissing(_) => 22,
        Rule::BoundToUnfit(_) => 23,
        Rule::BoundApart(_) => 24,
        Rule::BoundLoop => 25,
        Rule::ActsForLoop => 26,
        Rule::ExternalTaken(_) => 27,
        Rule::ExternalNotRecorded => 28,
        Rule::RunZero => 29,
        Rule::ExternalElsewhere(_) => 30,
        Rule::ClosesMissing => 31,
        Rule::ClosesIntake => 32,
        Rule::OwedHere => 33,
    }
}

const RULES: usize = 34;

#[test]
fn every_broken_record_is_named() {
    load(sound());
    let cases = [
        host_and_session_cases(),
        tab_cases(),
        block_cases(),
        binding_cases(),
        other_cases(),
    ]
    .concat();
    let covered: BTreeSet<_> = cases.iter().map(|(_, rule, _)| number(rule)).collect();
    assert_eq!(covered, (0..RULES).collect(), "every rule has a case");
    for (record, rule, change) in cases {
        assert_eq!(broken(change), [Broken { record, rule }]);
    }
}

#[test]
fn every_kind_of_record_is_checked_for_a_twin() {
    let twice = |change: fn(&mut Rows)| {
        let broken = broken(|r| {
            r.closes.push(close(CloseTarget::Tab(tab_key(1))));
            r.owed.push(owed(FAR));
            r.externals.push(external(9));
            change(r);
        });
        assert_eq!(broken.len(), 1, "{broken:?}");
        assert_eq!(broken[0].rule, Rule::StoredTwice);
    };
    twice(|r| r.sessions.push(r.sessions[1].clone()));
    twice(|r| r.tabs.push(r.tabs[0].clone()));
    twice(|r| r.closes.push(r.closes[0].clone()));
    twice(|r| r.owed.push(r.owed[0].clone()));
    twice(|r| r.externals.push(external(8)));
}

#[test]
fn one_block_in_two_spots_of_one_tab_is_in_two_places() {
    let twin = broken(|r| r.tabs[1].layout = row(5000, leaf(3), leaf(3)));
    let rule = Rule::PlacedTwice(tab_key(2));
    assert_eq!(
        twin,
        [Broken {
            record: a_block(3),
            rule
        }]
    );
}

#[test]
fn every_block_in_a_longer_loop_is_named() {
    let named = |change: fn(&mut Rows), rule: &Rule| {
        let expected = [1, 2, 3].map(|n| Broken {
            record: a_block(n),
            rule: rule.clone(),
        });
        assert_eq!(broken(change), expected);
    };
    named(
        |r| {
            block_mut(r, 1).bound_to = Some(block_key(2));
            block_mut(r, 2).bound_to = Some(block_key(3));
            block_mut(r, 3).bound_to = Some(block_key(1));
            // Bound to the loop, but not in it.
            block_mut(r, 4).bound_to = Some(block_key(1));
        },
        &Rule::BoundLoop,
    );
    named(
        |r| {
            block_mut(r, 1).acts_for = acts_for(2);
            block_mut(r, 2).acts_for = acts_for(3);
            block_mut(r, 3).acts_for = acts_for(1);
            block_mut(r, 4).acts_for = acts_for(1);
        },
        &Rule::ActsForLoop,
    );
}

#[test]
fn every_broken_record_is_reported_at_once() {
    let all = broken(|r| {
        block_mut(r, 1).revision = Revision::ZERO;
        block_mut(r, 4).detached = None;
        r.owed.push(owed(HOST));
    });
    assert_eq!(all.len(), 3, "{all:?}");
}

#[test]
fn a_reference_outlives_the_block_it_names() {
    let mut rows = sound();
    let gone = crate::support::here(200);
    let four = block_mut(&mut rows, 4);
    four.runs_in = Some(gone);
    four.started_by = party(Party::Block(gone), Evidence::Issued).into();
    four.acts_for = acts_for(200);
    four.detached = Some(detached(Why::ShownWith { block: gone.block }).into());
    rows.externals.push(external(200));
    rows.owed.push(owed(FAR));
    load(rows);
}
