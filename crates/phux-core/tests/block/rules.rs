//! Every rule a stored record can break, one broken record at a time.

use std::collections::BTreeSet;

use phux_core::block::{
    ActsFor, Alias, Broken, CloseTarget, CreatorGeneration, EndsWith, Evidence, External, Extra,
    Home, HostKey, MAX_LAYOUT_DEPTH, Model, Open, Outcome, Owed, Party, PendingClose, PendingStop,
    Record, Rows, Rule, Run, RunId, RunState, Why,
};
use phux_core::{InstanceId, OperationId, Revision, SessionLifetime, Stamp};

use crate::support::{
    FAR, HOST, INTAKE, acts_for, block, block_key, block_mut, detached, here, leaf, load, party,
    row, rows, session, session_key, tab, tab_key,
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
        closed: None,
        last_run: None,
        last_revision: None,
        extra: Extra::new(),
    }
}

fn close(target: CloseTarget) -> PendingClose {
    PendingClose {
        close: OperationId::from_bytes([5; 16]),
        by: party(Party::Unknown, Evidence::Unconfirmed).into(),
        target,
        asked: Stamp(1),
        until: Stamp(9),
        force: false,
        extra: Extra::new(),
    }
}

const fn owed(host: HostKey) -> Owed {
    Owed {
        host,
        block: block_key(1),
        close: OperationId::from_bytes([5; 16]),
        since: Stamp(1),
        force: false,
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

fn stop(run: Run) -> PendingStop {
    PendingStop {
        block: block_key(4),
        creator: "acme.board".parse().unwrap(),
        run: run.into(),
        ends_with: EndsWith::Server,
        bound_to: None,
        close: OperationId::from_bytes([5; 16]),
        since: Stamp(1),
        force: false,
        extra: Extra::new(),
    }
}

const fn stop_record() -> Record {
    Record::Stop {
        block: block_key(4),
        run: RunId::FIRST,
    }
}

fn unmatched(host: &str) -> Home {
    Home::Unmatched {
        host_name: host.to_owned(),
        old_id: 1,
    }
}

fn show_with(rows: &mut Rows, n: u8, with: u8) {
    let why = Why::ShownWith {
        block: block_key(with),
    };
    block_mut(rows, n).detached = Some(detached(why).into());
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
        (one.clone(), Rule::RevisionZero, |r| {
            r.sessions[1].revision = Revision::ZERO;
        }),
        (one.clone(), Rule::BadName, |r| {
            r.sessions[1].name.clear();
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
        (two.clone(), Rule::RevisionZero, |r| {
            r.tabs[1].revision = Revision::ZERO;
        }),
        (two.clone(), Rule::BadName, |r| {
            r.tabs[1].name = Some("a\nb".to_owned());
        }),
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
        (a_block(4), Rule::BorrowedHere, |r| {
            block_mut(r, 4).borrowed = true;
        }),
        (a_block(4), Rule::ShownNowhere(block_key(9)), |r| {
            show_with(r, 4, 9);
        }),
        (a_block(4), Rule::ShownNowhere(block_key(1)), |r| {
            show_with(r, 4, 1);
            block_mut(r, 4).session = INTAKE;
        }),
        (a_block(4), Rule::ShownNowhere(block_key(4)), |r| {
            show_with(r, 4, 4);
        }),
        (a_block(4), Rule::RunDisagrees, |r| {
            let mut late = run(RunId::FIRST);
            late.ended = Some(Stamp(2));
            block_mut(r, 4).run = Some(late.into());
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
        (a_block(4), Rule::BoundApart(block_key(1)), |r| {
            block_mut(r, 4).home = Home::On(FAR);
            block_mut(r, 4).bound_to = Some(block_key(1));
        }),
        (a_block(4), Rule::BoundApart(block_key(1)), |r| {
            block_mut(r, 1).home = unmatched("a");
            block_mut(r, 4).home = unmatched("b");
            block_mut(r, 4).bound_to = Some(block_key(1));
        }),
        (a_block(164), Rule::BoundTooDeep, |r| {
            // 64 deep is fine, and one more is not.
            r.blocks.extend((100..=164).map(block));
            for n in 101..=164 {
                block_mut(r, n).bound_to = Some(block_key(n - 1));
            }
        }),
        (a_block(4), Rule::BoundLoop, |r| {
            block_mut(r, 4).bound_to = Some(block_key(4));
        }),
    ]
}

fn other_cases() -> Vec<Case> {
    let closing = Record::Close(OperationId::from_bytes([5; 16]));
    let External { creator, id, .. } = external(3);
    let named = Record::External { creator, id };
    vec![
        (closing.clone(), Rule::ClosesMissing, |r| {
            r.closes.push(close(CloseTarget::Tab(tab_key(9))));
        }),
        (closing.clone(), Rule::ClosesMissing, |r| {
            r.closes.push(close(CloseTarget::Block(block_key(9))));
        }),
        (closing.clone(), Rule::ClosesMissing, |r| {
            r.closes.push(close(CloseTarget::Session(session_key(9))));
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
            Record::Owed {
                host: FAR,
                block: block_key(1),
            },
            Rule::OwedButHere,
            |r| {
                block_mut(r, 1).home = Home::On(FAR);
                r.owed.push(owed(FAR));
            },
        ),
        (stop_record(), Rule::StopButHere, |r| {
            block_mut(r, 4).run = Some(run(RunId::FIRST).into());
            r.stops.push(stop(run(RunId::FIRST)));
        }),
        (stop_record(), Rule::StopOver, |r| {
            let mut over = run(RunId::FIRST);
            over.state = RunState::Ended;
            r.stops.push(stop(over));
        }),
        (named.clone(), Rule::ExternalElsewhere(block_key(3)), |r| {
            r.externals.push(external(3));
        }),
        (named.clone(), Rule::ExternalElsewhere(block_key(3)), |r| {
            // Another host's block carries it, so it is not this host's id.
            block_mut(r, 3).external = Some(external(3).id);
            block_mut(r, 3).home = Home::On(FAR);
            r.externals.push(external(3));
        }),
        (named, Rule::ExternalNotClosed(block_key(3)), |r| {
            block_mut(r, 3).external = Some(external(3).id);
            r.externals.push(External {
                closed: Some(Stamp(1)),
                ..external(3)
            });
        }),
    ]
}

/// Names every rule once. A new rule does not compile until it is listed,
/// and [`every_broken_record_is_named`] fails until it has a case.
macro_rules! every_rule {
    ($($rule:ident)*) => {
        const fn name(rule: &Rule) -> &'static str {
            match rule {
                $(Rule::$rule { .. } => stringify!($rule),)*
            }
        }

        const RULES: &[&str] = &[$(stringify!($rule)),*];
    };
}

every_rule! {
    StoredTwice RevisionZero BadName
    IntakeMissing IntakeEphemeral NameTaken OrdersOtherTab OrdersTabTwice EphemeralEmpty
    NoSession NotOrdered TooDeep HoldsMissing HoldsForeign
    PlacedTwice PlacedAndDetached NoPlace ShownNowhere NotPlaceable
    AliasTaken AliasNotSpent HomeIsHere BorrowedHere
    Unbound BoundToMissing BoundToUnfit BoundApart BoundLoop BoundTooDeep ActsForLoop
    ExternalTaken ExternalNotRecorded ExternalElsewhere ExternalNotClosed
    RunZero RunDisagrees
    ClosesMissing ClosesIntake OwedHere OwedButHere StopButHere StopOver
}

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
    let covered: BTreeSet<_> = cases.iter().map(|(_, rule, _)| name(rule)).collect();
    assert_eq!(covered, RULES.iter().copied().collect());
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
    twice(|r| {
        let mut later = run(RunId(9));
        r.stops.push(stop(later.clone()));
        later.state = RunState::Stopping;
        r.stops.push(stop(later));
    });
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
    let gone = here(200);
    let four = block_mut(&mut rows, 4);
    four.runs_in = Some(gone);
    four.started_by = party(Party::Block(gone), Evidence::Issued).into();
    four.acts_for = acts_for(200);
    rows.externals.push(external(200));
    rows.owed.push(owed(FAR));
    load(rows);
}

#[test]
fn a_tab_of_another_session_is_not_this_ones_to_order() {
    let all = broken(|r| {
        let mut other = session(2);
        other.tabs.push(tab_key(2));
        r.sessions.push(other);
    });
    let rule = Rule::OrdersOtherTab(tab_key(2));
    let record = Record::Session(session_key(2));
    assert_eq!(all, [Broken { record, rule }]);
}

#[test]
fn a_tab_without_its_session_is_named() {
    let all = broken(|r| r.tabs[1].session = session_key(9));
    let missing = Broken {
        record: Record::Tab(tab_key(2)),
        rule: Rule::NoSession(session_key(9)),
    };
    assert!(all.contains(&missing), "{all:?}");
}

#[test]
fn the_first_of_two_spots_is_the_one_shown_first() {
    // Keys say tab 1 comes first; the session says tab 2 does.
    let twin = broken(|r| {
        r.tabs[1].layout = row(5000, leaf(3), leaf(1));
        r.sessions[1].tabs.reverse();
    });
    let rule = Rule::PlacedTwice(tab_key(2));
    let record = a_block(1);
    assert_eq!(twin, [Broken { record, rule }]);
}

#[test]
fn two_blocks_shown_with_each_other_are_shown_nowhere() {
    let all = broken(|r| {
        r.blocks.push(block(5));
        show_with(r, 4, 5);
        show_with(r, 5, 4);
    });
    let shown = |n, with| Broken {
        record: a_block(n),
        rule: Rule::ShownNowhere(block_key(with)),
    };
    assert_eq!(all, [shown(4, 5), shown(5, 4)]);
}

#[test]
fn a_loop_through_a_block_on_another_host_is_still_a_loop() {
    let all = broken(|r| {
        // 1 lives on the other host and is shown here.
        block_mut(r, 1).home = Home::On(FAR);
        block_mut(r, 1).acts_for = acts_for(4);
        let mut far = here(1);
        far.host = FAR;
        let who = party(Party::Block(far), Evidence::Relayed { by: FAR });
        block_mut(r, 4).acts_for = ActsFor::One(Box::new(who.into())).into();
    });
    let looped = |n| Broken {
        record: a_block(n),
        rule: Rule::ActsForLoop,
    };
    assert_eq!(all, [looped(1), looped(4)]);
}

#[test]
fn another_hosts_creator_numbers_its_own_blocks() {
    let mut rows = sound();
    for n in [3, 4] {
        block_mut(&mut rows, n).external = Some(external(3).id);
    }
    block_mut(&mut rows, 4).home = Home::On(FAR);
    rows.externals.push(external(3));
    load(rows);
}

#[test]
fn a_run_says_one_thing() {
    use RunState::{Ended, Failed, Lost, Running, Starting, Stopping};
    let exited = Outcome::Exited { code: 0 };
    let failed = Outcome::NotStarted {
        stage: "exec".to_owned(),
        errno: Some(2),
    };
    let later = Open::Unknown(serde_json::json!("evaporated"));
    let agrees = |state, ended: bool, outcome: Option<Open<Outcome>>| {
        let mut run = run(RunId::FIRST);
        run.state = state;
        run.ended = ended.then_some(Stamp(2));
        run.outcome = outcome;
        run.agrees()
    };
    for state in [Starting, Running, Stopping, Lost] {
        assert!(agrees(state, false, None), "{state:?}");
        assert!(!agrees(state, true, None), "{state:?}");
        assert!(
            !agrees(state, false, Some(exited.clone().into())),
            "{state:?}"
        );
        assert!(
            !agrees(state, true, Some(exited.clone().into())),
            "{state:?}"
        );
    }
    for (state, own, other) in [(Ended, &exited, &failed), (Failed, &failed, &exited)] {
        assert_eq!(own.ends_in(), state);
        assert!(agrees(state, true, Some(own.clone().into())));
        assert!(agrees(state, true, Some(later.clone())));
        assert!(!agrees(state, true, Some(other.clone().into())));
        assert!(!agrees(state, true, None));
        assert!(!agrees(state, false, Some(own.clone().into())));
    }
}
