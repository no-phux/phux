//! Cases where two rules meet.

use phux_core::block::{
    Applied, BlockRef, CloseTarget, Command, CreatorGeneration, Delta, Event, Filled, Given, Home,
    Model, NewBlock, Op, Outcome, PlaceAt, Reach, Refusal, Role, Rule, Side, StartNow, Why, apply,
};
use phux_core::{SequentialKeys, SessionLifetime, Stamp};

use super::host::{
    Host, LOCAL, OUTSIDE, SERVER, announced, beside, close, creator, detached, new_block, new_tab,
    open, owner,
};
use crate::support::{FACTS, FAR, HOST, INTAKE, block_key, block_mut, leaf, load, rows, tab_key};

#[test]
fn an_unmatched_block_counts_as_borrowed() {
    let mut rows = rows(vec![leaf(1)], &[]);
    let home = Home::Unmatched {
        host_name: "far".to_owned(),
        old_id: 7,
    };
    block_mut(&mut rows, 1).home = home;
    let mut host = Host::new();
    host.model = load(rows);
    let closed = host.ok(close(CloseTarget::Tab(tab_key(1)), 0));
    let gone = phux_core::block::Gone::Unshown;
    assert!(
        closed
            .transition
            .events
            .contains(&Event::Left(block_key(1), gone))
    );
    assert!(closed.effects.is_empty() && host.model.owed().count() == 0);
}

#[test]
fn a_close_without_undo_still_says_it_landed() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let pending = host.ok(close(CloseTarget::Block(a), 5000)).operation;
    let now = host.ok(close(CloseTarget::Block(a), 0));
    for close in [pending, now.operation] {
        let landed = Event::CloseLanded(close);
        assert!(
            now.transition.events.contains(&landed),
            "{:?}",
            now.transition.events
        );
    }
}

#[test]
fn a_locked_tab_whose_last_block_is_stopping_waits_for_it() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let b = host.block(beside(a, Side::Right));
    let tab = host.tab(a);
    host.ok(Op::TabLock { tab, locked: true });
    let run = host.run(a);
    host.ok(Op::StopRun {
        block: a,
        run,
        force: false,
    });
    host.ended(b, Outcome::Exited { code: 0 });
    assert_eq!(
        host.refused(close(CloseTarget::Block(a), 0)),
        Refusal::TabLocked(tab)
    );
    host.ended(a, Outcome::Exited { code: 0 });
    assert!(host.model.tab(tab).is_none());
}

#[test]
fn removals_come_before_what_takes_their_place() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let moved = host.ok(Op::Place {
        block: a,
        at: new_tab(session),
    });
    let first = &moved.transition.deltas[0];
    assert!(
        matches!(first, Delta::DropTab(_)),
        "{:?}",
        moved.transition.deltas
    );
}

#[test]
fn a_place_that_names_nothing_real_is_refused_not_mended() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let why = Why::ShownWith {
        block: block_key(0xee),
    };
    let refused = host.refused(Op::Place {
        block: a,
        at: PlaceAt::Detached { session, why },
    });
    assert!(matches!(refused, Refusal::Breaks(b) if matches!(b.rule, Rule::ShownNowhere(_))));
}

#[test]
fn a_block_drawn_in_one_and_bound_to_another_stays_with_its_other_half() {
    let mut host = Host::new();
    let session = host.work();
    let other = host.session("other", SessionLifetime::Persistent, Vec::new());
    let parent = host.block(new_tab(session));
    let shows = host.block(new_tab(session));
    let bound = NewBlock {
        bound_to: Some(parent),
        ..new_block(LOCAL)
    };
    let why = Why::ShownWith { block: shows };
    let drawn = host.open(bound, PlaceAt::Detached { session, why });
    host.ok(Op::Place {
        block: shows,
        at: new_tab(other),
    });
    let left = host.model.block(drawn).unwrap();
    assert_eq!(left.session, session);
    assert_eq!(left.detached.as_ref().unwrap().why, Why::NotPlaced.into());
}

#[test]
fn a_block_that_is_closing_is_not_handed_out_as_open() {
    let mut host = Host::new();
    let session = host.work();
    let talk = host.announce(announced("talk"), new_tab(session));
    let pending = host.ok(close(CloseTarget::Block(talk), 5000)).operation;
    let asked = NewBlock {
        start: StartNow::Yes,
        ..announced("talk")
    };
    let refused = host.refused(open(asked, new_tab(session)));
    assert_eq!(refused, Refusal::Closing(pending));
    // Its creator announcing it changes nothing about the close.
    let quiet = NewBlock {
        reach: Reach::OwnerOnly,
        ..announced("talk")
    };
    host.announce(quiet, detached(INTAKE));
    assert!(host.model.is_closing(talk));
    assert_eq!(host.model.block(talk).unwrap().reach, Reach::OwnerOnly);
}

#[test]
fn a_conversation_drawn_where_it_ran_is_drawn_where_it_runs() {
    let mut host = Host::new();
    let session = host.work();
    let old = host.block(new_tab(session));
    let new = host.block(beside(old, Side::Right));
    let local = |block| Some(BlockRef { host: HOST, block });
    let bound = NewBlock {
        bound_to: Some(old),
        runs_in: local(old),
        ..announced("talk")
    };
    let why = Why::ShownWith { block: old };
    let talk = host.announce(bound, PlaceAt::Detached { session, why });
    let outside = creator(OUTSIDE, 3);
    let to = |bound_to, runs_in| Op::Rebind {
        block: talk,
        bound_to,
        runs_in,
    };
    host.try_as(&outside, to(Some(new), local(new))).unwrap();
    assert_eq!(host.model.position(talk), Some((host.tab(new), new)));
    let why = |host: &Host| {
        host.model
            .block(talk)
            .unwrap()
            .detached
            .as_ref()
            .unwrap()
            .why
            .clone()
    };
    assert_eq!(why(&host), Why::ShownWith { block: new }.into());
    host.try_as(&outside, to(None, None)).unwrap();
    assert_eq!(why(&host), Why::NotPlaced.into());
}

#[test]
fn only_an_announced_block_changes_whom_it_acts_for() {
    let mut host = Host::new();
    let session = host.work();
    let plain = host.block(new_tab(session));
    let talk = host.announce(announced("talk"), detached(session));
    let shared = |block| Op::SetActsFor {
        block,
        acts_for: Role::Shared,
    };
    let refused = host.try_as(&creator(LOCAL, 3), shared(plain)).unwrap_err();
    assert!(matches!(refused, Refusal::Invalid(_)));
    assert_eq!(
        host.try_as(&creator(LOCAL, 3), shared(talk)).unwrap_err(),
        Refusal::NotTheOwner
    );
    host.try_as(&creator(OUTSIDE, 3), shared(talk)).unwrap();
}

#[test]
fn a_creator_speaks_only_for_blocks_of_its_own_host() {
    let mut host = Host::new();
    let session = host.work();
    let far = host.remote(false, new_tab(session));
    let run = host.run(far);
    let ended = Op::RunEnded {
        block: far,
        run,
        outcome: Outcome::Unobserved,
        why: None,
    };
    assert_eq!(
        host.try_as(&creator(LOCAL, 0), ended).unwrap_err(),
        Refusal::NotTheOwner
    );
    // Its own host numbers its runs, and may be further on.
    host.report(Op::RunStarted {
        block: far,
        run,
        generation: CreatorGeneration(8),
        proc: None,
    });
    host.ended(far, Outcome::Unobserved);
    let run = phux_core::block::RunId(5);
    let generation = CreatorGeneration(9);
    host.report(Op::RunStarted {
        block: far,
        run,
        generation,
        proc: None,
    });
    assert_eq!(host.run(far), run);
    assert_eq!(host.model.block(far).unwrap().home, Home::On(FAR));
}

#[test]
fn a_run_never_goes_back_to_an_older_registration() {
    let mut host = Host::new();
    let talk = host.announce(announced("talk"), detached(INTAKE));
    let run = host.run(talk);
    let resumed = Op::RunResumed {
        block: talk,
        run,
        generation: CreatorGeneration(2),
        proc: None,
    };
    assert_eq!(
        host.try_as(&creator(OUTSIDE, 2), resumed).unwrap_err(),
        Refusal::NotTheOwner
    );
}

#[test]
fn undo_puts_nothing_into_a_closing_session() {
    let mut host = Host::new();
    let session = host.work();
    let named = Op::SessionRename {
        session,
        name: "play".to_owned(),
    };
    let original = host.ok(named).operation;
    let pending = host
        .ok(close(CloseTarget::Session(session), 5000))
        .operation;
    assert_eq!(
        host.refused(Op::Undo { original }),
        Refusal::Closing(pending)
    );
}

#[test]
fn the_server_must_describe_every_new_block() {
    let model = Model::new(HOST, INTAKE, Stamp(1));
    let creators = [(LOCAL.parse().unwrap(), [CreatorGeneration(1)].into())].into();
    let filled = Filled {
        facts: FACTS,
        started_by: owner().attribution(),
    };
    let op = open(new_block(LOCAL), detached(INTAKE));
    let operation = phux_core::OperationId::from_bytes([1; 16]);
    let command = Command { operation, op };
    let run = |filled: &[Filled]| -> Result<Applied, Refusal> {
        let given = Given {
            server: SERVER,
            creators: &creators,
            filled,
            may: &|_, _| true,
        };
        let mut keys = SequentialKeys::new(*b"blockkey");
        apply(&model, &command, &given, &owner(), Stamp(2), &mut keys)
    };
    assert!(run(std::slice::from_ref(&filled)).is_ok());
    assert!(matches!(run(&[]), Err(Refusal::Invalid(_))));
    assert!(matches!(
        run(&[filled.clone(), filled]),
        Err(Refusal::Invalid(_))
    ));
}

#[test]
fn a_tab_with_nothing_staying_is_not_locked() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let tab = host.tab(a);
    let lock = |locked| Op::TabLock { tab, locked };
    host.ok(lock(true));
    let unlocked = host.ok(lock(false)).operation;
    host.ok(close(CloseTarget::Block(a), 5000));
    assert_eq!(host.refused(lock(true)), Refusal::NothingToLock(tab));
    let undo = Op::Undo { original: unlocked };
    assert_eq!(host.refused(undo), Refusal::NothingToLock(tab));
}

#[test]
fn a_lock_counts_a_block_that_is_stopping_as_gone() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let (tab, run) = (host.tab(a), host.run(a));
    let force = false;
    host.ok(Op::StopRun {
        block: a,
        run,
        force,
    });
    let locked = true;
    assert_eq!(
        host.refused(Op::TabLock { tab, locked }),
        Refusal::NothingToLock(tab)
    );
    // Beside one that stays there is something to lock, and that one stays.
    let b = host.block(beside(a, phux_core::block::Side::Right));
    host.ok(Op::TabLock { tab, locked });
    let at = detached(session);
    assert_eq!(
        host.refused(Op::Place { block: b, at }),
        Refusal::TabLocked(tab)
    );
}

#[test]
fn a_placeholder_shown_with_what_replaces_it_leaves_it_unplaced() {
    let mut rows = rows(vec![leaf(1)], &[2]);
    let old = block_mut(&mut rows, 2);
    old.home = Home::Unmatched {
        host_name: "far".to_owned(),
        old_id: 7,
    };
    let why = Why::ShownWith {
        block: block_key(1),
    };
    old.detached = Some(crate::support::detached(why).into());
    let mut host = Host::new();
    host.model = load(rows);
    let at = PlaceAt::InsteadOf {
        block: block_key(2),
    };
    host.ok(Op::Place {
        block: block_key(1),
        at,
    });
    let block = host.model.block(block_key(1)).unwrap();
    assert_eq!(block.detached.as_ref().unwrap().why, Why::NotPlaced.into());
}

#[test]
fn a_refusal_says_what_a_person_can_do() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let child = NewBlock {
        bound_to: Some(a),
        ..new_block(LOCAL)
    };
    let child = host.open(child, detached(session));
    let on = phux_core::block::Record::Block(child);
    host.forbidden = vec![(phux_core::Verb::Terminate, on.clone())];
    let refused = host.refused(close(CloseTarget::Block(a), 0));
    let verb = phux_core::Verb::Terminate;
    assert_eq!(
        refused,
        Refusal::Unauthorized {
            verb,
            on,
            bound_to: Some(a)
        }
    );
    let expected =
        format!("not allowed to end block {child}, which is bound to block {a} and goes with it");
    assert_eq!(refused.to_string(), expected);
    let lost = Refusal::Uncertain(a).to_string();
    assert!(lost.contains("close it"), "{lost}");
}

#[test]
fn nothing_is_heard_about_a_block_whose_host_is_not_known() {
    let mut rows = rows(vec![leaf(1)], &[]);
    let block = block_key(1);
    block_mut(&mut rows, 1).home = Home::Unmatched {
        host_name: "far".to_owned(),
        old_id: 7,
    };
    let mut host = Host::new();
    host.model = load(rows);
    let started = Op::RunStarted {
        block,
        run: phux_core::block::RunId::FIRST,
        generation: CreatorGeneration(1),
        proc: None,
    };
    let refused = host.try_as(&phux_core::block::Caller::server(), started);
    assert!(matches!(refused, Err(Refusal::Invalid(_))));
}

#[test]
fn two_blocks_are_never_drawn_in_each_other() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let shown = |block| PlaceAt::Detached {
        session,
        why: Why::ShownWith { block },
    };
    let bound = NewBlock {
        bound_to: Some(a),
        ..announced("talk")
    };
    let b = host.announce(bound, shown(a));
    let c = host.block(shown(b));
    let runs_in = Some(BlockRef {
        host: HOST,
        block: c,
    });
    let rebind = Op::Rebind {
        block: b,
        bound_to: None,
        runs_in,
    };
    host.try_as(&creator(OUTSIDE, 3), rebind).unwrap();
    let why = &host.model.block(b).unwrap().detached.as_ref().unwrap().why;
    assert_eq!(*why, Why::NotPlaced.into());
}

#[test]
fn a_move_between_tabs_of_one_session_is_told_once() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let b = host.block(beside(a, Side::Right));
    let c = host.block(new_tab(session));
    let at = beside(c, Side::Right);
    let moved = host.ok(Op::Place { block: b, at });
    assert_eq!(moved.transition.events, [Event::Moved(b)]);
    let swapped = host.ok(Op::Swap { a, b });
    let both = [a, b].map(Event::Moved);
    assert_eq!(swapped.transition.events, both);
}

#[test]
fn a_binding_has_a_deepest_level() {
    let mut host = Host::new();
    let session = host.work();
    let mut last = host.block(new_tab(session));
    let first = last;
    let bound = |to| NewBlock {
        bound_to: Some(to),
        ..new_block(LOCAL)
    };
    for _ in 1..phux_core::block::MAX_BOUND_DEPTH {
        last = host.open(bound(last), detached(session));
    }
    let refused = host.refused(open(bound(last), detached(session)));
    assert!(matches!(refused, Refusal::Breaks(b) if b.rule == Rule::BoundTooDeep));
    // Nor by putting something under what is there already.
    let talk = NewBlock {
        bound_to: None,
        ..announced("talk")
    };
    let talk = host.announce(talk, detached(session));
    host.open(bound(talk), detached(session));
    let rebind = Op::Rebind {
        block: talk,
        bound_to: Some(last),
        runs_in: None,
    };
    let refused = host.try_as(&creator(OUTSIDE, 3), rebind).unwrap_err();
    assert!(matches!(refused, Refusal::Breaks(b) if b.rule == Rule::BoundTooDeep));
    let closed = host.ok(close(CloseTarget::Block(first), 0));
    assert_eq!(closed.effects.len(), phux_core::block::MAX_BOUND_DEPTH);
}

#[test]
fn nothing_is_bound_to_a_block_that_waits_to_be_matched() {
    let mut rows = rows(vec![leaf(1)], &[2]);
    for n in [1, 2] {
        block_mut(&mut rows, n).home = Home::Unmatched {
            host_name: "far".to_owned(),
            old_id: n.into(),
        };
    }
    let mut host = Host::new();
    host.model = load(rows);
    let rebind = Op::Rebind {
        block: block_key(2),
        bound_to: Some(block_key(1)),
        runs_in: None,
    };
    let refused = host
        .try_as(&phux_core::block::Caller::server(), rebind)
        .unwrap_err();
    assert!(matches!(refused, Refusal::Invalid(_)), "{refused}");
    // So a person can always put the real one in its place.
    let at = PlaceAt::InsteadOf {
        block: block_key(1),
    };
    host.ok(open(new_block(LOCAL), at));
}
