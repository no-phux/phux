//! What stays known of a block that left: how it ended, what a person chose for
//! it, and what its creator calls it.

use phux_core::block::{
    Applied, CloseTarget, CreatorGeneration, Effect, Event, External, FORGET_IDS_AFTER_MS, Gone,
    Model, NewBlock, OnEnd, Op, Open, Outcome, Reach, Refusal, RunState, StartNow, StopBy,
    Withdrawn, read_row, write_row,
};

use super::host::{
    Host, LOCAL, OUTSIDE, announced, close, creator, detached, new_block, new_tab, open,
};

fn id_of<'a>(host: &'a Host, id: &str) -> Option<&'a External> {
    let (creator, id) = (OUTSIDE.parse().unwrap(), id.parse().unwrap());
    host.model.external(&creator, &id)
}

/// Where the end of a run is told, and where that its block left.
fn told(events: &[Event], how: &Outcome) -> (Option<usize>, Option<usize>) {
    let at = |wanted: &dyn Fn(&Event) -> bool| events.iter().position(wanted);
    let ended = at(&|event| {
        matches!(event, Event::RunChanged { state: RunState::Ended, outcome: Some(is), .. }
            if is.known() == Some(how))
    });
    (ended, at(&|event| matches!(event, Event::Left(..))))
}

#[test]
fn a_run_says_how_it_ended_when_its_block_goes_with_it() {
    let mut host = Host::new();
    let session = host.work();
    let how = Outcome::Exited { code: 3 };
    let goes = NewBlock {
        on_end: OnEnd::Remove,
        ..new_block(LOCAL)
    };
    let shell = host.open(goes, new_tab(session));
    let done = host.ended(shell, how.clone());
    let (ended, left) = told(&done.transition.events, &how);
    assert!(
        ended.is_some() && ended < left,
        "{:?}",
        done.transition.events
    );

    // Closed first, it ends when nothing shows it any more.
    let shell = host.block(new_tab(session));
    let run = host.run(shell);
    host.ok(close(CloseTarget::Block(shell), 0));
    let done = host.report(Op::RunEnded {
        block: shell,
        run,
        outcome: how.clone(),
        why: None,
    });
    assert!(told(&done.transition.events, &how).0.is_some());

    // Its creator says so, taking it back.
    let talk = host.announce(announced("talk"), detached(session));
    let withdraw = Op::Withdraw {
        block: talk,
        why: Withdrawn::Ended {
            outcome: how.clone().into(),
        },
    };
    let done = host.try_as(&creator(OUTSIDE, 3), withdraw).unwrap();
    let (ended, left) = told(&done.transition.events, &how);
    assert!(ended.is_some() && ended < left);
}

#[test]
fn opening_something_again_is_no_choice_and_undoes_none() {
    let reopened = |reach| NewBlock {
        start: StartNow::Yes,
        reach,
        ..announced("talk")
    };
    let says = |reach| NewBlock {
        reach,
        ..announced("talk")
    };
    let (all, owner) = (Reach::Granted, Reach::OwnerOnly);
    // What a person set before the close, what the one who opened it again
    // asked for, what the creator says then, and what it is.
    let cases = [
        (None, all, owner, owner),
        (None, all, all, all),
        (Some(owner), all, all, owner),
        (Some(all), all, owner, all),
        (None, owner, all, owner),
        (Some(all), owner, all, owner),
    ];
    for (set, asked, said, is) in cases {
        let mut host = Host::new();
        let session = host.work();
        let talk = host.announce(announced("talk"), detached(session));
        if let Some(reach) = set {
            host.ok(Op::SetReach { block: talk, reach });
        }
        host.ok(close(CloseTarget::Block(talk), 0));
        assert_eq!(id_of(&host, "talk").unwrap().reach, set);
        let back = host.open(reopened(asked), new_tab(session));
        assert_eq!(back, talk);
        host.announce(says(said), detached(session));
        let block = host.model.block(talk).unwrap();
        assert_eq!(block.reach, is, "{set:?} {asked:?} {said:?}");
    }
}

#[test]
fn an_id_is_forgotten_when_nobody_can_miss_it() {
    let mut host = Host::new();
    let session = host.work();
    let names = [
        "ended", "archived", "unshared", "closed", "stopping", "here",
    ];
    let blocks = names.map(|name| host.announce(announced(name), detached(session)));
    let by = creator(OUTSIDE, 3);
    let withdraw = |block, why| Op::Withdraw { block, why };
    let ended = Withdrawn::Ended {
        outcome: Outcome::Finished { ok: true }.into(),
    };
    for (block, why) in [
        (blocks[0], ended),
        (blocks[1], Withdrawn::Archived),
        (blocks[2], Withdrawn::NotShared),
    ] {
        host.now += 10;
        host.try_as(&by, withdraw(block, why)).unwrap();
    }
    host.ok(close(CloseTarget::Block(blocks[3]), 0));
    host.report(Op::RunEnded {
        block: blocks[3],
        run: phux_core::block::RunId::FIRST,
        outcome: Outcome::Finished { ok: true },
        why: None,
    });
    // Ended with what it was bound to, and still to be stopped.
    let lead = host.block(new_tab(session));
    host.report(Op::Rebind {
        block: blocks[4],
        bound_to: Some(lead),
        runs_in: None,
    });
    host.ended(lead, Outcome::Exited { code: 0 });
    assert_eq!(host.model.stops().count(), 1);
    let left = id_of(&host, "ended").unwrap().left.unwrap();
    assert!(id_of(&host, "here").unwrap().left.is_none());

    let forget = |at_most| Op::ForgetIds { at_most };
    let known = |host: &Host| names.map(|name| id_of(host, name).is_some());
    assert_eq!(host.refused(forget(9)), Refusal::NotTheOwner);
    // The next request comes one later than this.
    host.now = left.0 + FORGET_IDS_AFTER_MS - 2;
    host.report(forget(9));
    assert_eq!(known(&host), [true; 6], "a moment too early");
    host.now += FORGET_IDS_AFTER_MS;
    // A kept answer may still be asked for.
    host.report(forget(0));
    assert_eq!(known(&host), [true; 6]);
    host.report(forget(1));
    assert_eq!(known(&host), [false, true, true, true, true, true]);
    host.report(forget(9));
    assert_eq!(known(&host), [false, false, true, true, true, true]);
    // Announced again, it is something new.
    let again = host.announce(announced("ended"), detached(session));
    assert_ne!(again, blocks[0]);
    assert_eq!(host.run(again), phux_core::block::RunId::FIRST);
}

#[test]
fn an_id_a_kept_answer_names_is_not_forgotten() {
    let mut host = Host::new();
    let session = host.work();
    let opened = NewBlock {
        external: Some("talk".parse().unwrap()),
        ..new_block(OUTSIDE)
    };
    let done = host.ok(open(opened, new_tab(session)));
    let talk = done.reply.blocks[0].block;
    let archived = Op::Withdraw {
        block: talk,
        why: Withdrawn::Archived,
    };
    let gone = host.report(archived);
    let left = Event::Left(talk, Gone::Withdrawn);
    assert!(gone.transition.events.contains(&left));
    host.now += 2 * FORGET_IDS_AFTER_MS;
    host.report(Op::ForgetIds { at_most: 9 });
    assert!(id_of(&host, "talk").is_some());
    host.model
        .prune_receipts(phux_core::Stamp(host.now), 0, phux_core::Stamp(0));
    host.report(Op::ForgetIds { at_most: 9 });
    assert!(id_of(&host, "talk").is_none());
}

#[test]
fn an_older_id_says_nothing_of_when_it_left() {
    let mut host = Host::new();
    let session = host.work();
    host.announce(announced("talk"), detached(session));
    let mut row = serde_json::to_value(id_of(&host, "talk").unwrap()).unwrap();
    for field in ["left", "unshared", "reach"] {
        assert!(row.as_object_mut().unwrap().remove(field).is_some());
    }
    let read: External = read_row(&write_row(&row).unwrap()).unwrap();
    assert_eq!((read.left, read.unshared, read.reach), (None, false, None));
}

/// A creator that was away when someone stopped its run is told once it has
/// it again, whatever was heard of the run in between.
#[test]
fn a_stop_waits_for_whoever_has_the_run_next() {
    for (lost, force) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut host = Host::new();
        let session = host.work();
        let talk = host.announce(announced("talk"), detached(session));
        let run = host.run(talk);
        if lost {
            host.report(Op::RunLost { block: talk, run });
        }
        let stop = |force| Op::StopRun {
            block: talk,
            run,
            force,
        };
        host.ok(stop(force));
        // Asked more gently later, it is still killed.
        host.ok(stop(false));
        host.register(OUTSIDE, 4);
        let resumed = Op::RunResumed {
            block: talk,
            run,
            generation: CreatorGeneration(4),
            proc: None,
        };
        let done = host.try_as(&creator(OUTSIDE, 4), resumed).unwrap();
        let told = |applied: &Applied| match &applied.effects[..] {
            [
                Effect::Stop {
                    generation, force, ..
                },
            ] => Some((generation.0, *force)),
            _ => None,
        };
        assert_eq!(told(&done), Some((4, force)), "lost {lost}");
        let run_now = |host: &Host| host.model.block(talk).unwrap().run.clone().unwrap();
        assert_eq!(run_now(&host).state, RunState::Stopping);
        // Announcing it says the same as resuming it.
        host.register(OUTSIDE, 5);
        let by = creator(OUTSIDE, 5);
        let done = host.try_as(&by, open(announced("talk"), detached(session)));
        assert_eq!(told(&done.unwrap()), Some((5, force)));
        // Closed politely, it is still killed if someone wanted that.
        host.ok(close(CloseTarget::Block(talk), 0));
        assert_eq!(host.model.stops().next().unwrap().force, force);
    }
}

#[test]
fn a_new_run_was_never_asked_to_stop() {
    let mut host = Host::new();
    let session = host.work();
    let kept = NewBlock {
        on_end: OnEnd::Keep,
        ..new_block(LOCAL)
    };
    let shell = host.open(kept, new_tab(session));
    let run = host.run(shell);
    host.ok(Op::StopRun {
        block: shell,
        run,
        force: true,
    });
    host.ended(shell, Outcome::Signaled { signal: 9 });
    let row = host.model.block(shell).unwrap();
    assert_eq!(row.run.as_ref().unwrap().stop, Some(StopBy::Force.into()));
    let expected = row.revision;
    host.ok(Op::RunAgain {
        block: shell,
        expected,
        options_digest: None,
    });
    let row = host.model.block(shell).unwrap();
    assert_eq!(row.run.as_ref().unwrap().stop, None);
}

/// A later build may ask in a way this one does not know.
#[test]
fn an_unknown_way_to_stop_is_kept_and_kills_nothing_at_once() {
    let mut host = Host::new();
    let session = host.work();
    let shell = host.block(new_tab(session));
    let run = host.run(shell);
    let later = Open::<StopBy>::Unknown(serde_json::json!({"in": 30}));
    let mut rows = host.model.clone().into_rows();
    for block in &mut rows.blocks {
        let run = block.run.as_mut().unwrap();
        run.state = RunState::Stopping;
        run.stop = Some(later.clone());
    }
    host.model = Model::load(rows).unwrap();
    let forced = |applied: &Applied| match &applied.effects[..] {
        [Effect::Stop { force, .. }] => Some(*force),
        _ => None,
    };
    let stop = |force| Op::StopRun {
        block: shell,
        run,
        force,
    };
    let now = |host: &Host| {
        let block = host.model.block(shell).unwrap();
        block.run.as_ref().unwrap().stop.clone().unwrap()
    };
    assert_eq!(forced(&host.ok(stop(false))), Some(false));
    assert_eq!(now(&host), later);
    assert_eq!(forced(&host.ok(stop(true))), Some(true));
    assert_eq!(now(&host), StopBy::Force.into());
}

/// Ids are kept by name, so what left first must not depend on it.
#[test]
fn the_id_that_left_first_is_forgotten_first() {
    let mut host = Host::new();
    let session = host.work();
    let order = ["m", "z", "a", "q"];
    let blocks = order.map(|name| host.announce(announced(name), detached(session)));
    for block in blocks {
        host.now += 10;
        let why = Withdrawn::Archived;
        let withdraw = Op::Withdraw { block, why };
        host.try_as(&creator(OUTSIDE, 3), withdraw).unwrap();
    }
    host.now += 2 * FORGET_IDS_AFTER_MS;
    for forgotten in 1..=order.len() {
        host.report(Op::ForgetIds { at_most: 1 });
        let known = order.map(|name| id_of(&host, name).is_some());
        let expected = [0, 1, 2, 3].map(|at| at >= forgotten);
        assert_eq!(known, expected);
    }
}
