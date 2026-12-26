//! Which registrations of a creator are heard.

use phux_core::block::{
    Caller, CloseTarget, CreatorGeneration, Effect, EndsWith, NewBlock, OnEnd, Op, Outcome,
    Refusal, Role, RunState, Withdrawn,
};

use super::host::{
    Host, LOCAL, OUTSIDE, announced, close, creator, detached, new_block, new_tab, open,
};
use crate::support::INTAKE;

const fn generation(n: u64) -> CreatorGeneration {
    CreatorGeneration(n)
}

#[test]
fn an_earlier_registration_is_not_heard() {
    let mut host = Host::new();
    let session = host.work();
    let kept = NewBlock {
        on_end: OnEnd::Keep,
        ..announced("talk")
    };
    let talk = host.announce(kept, detached(INTAKE));
    let run = host.run(talk);
    host.register(OUTSIDE, 4);
    let other = host.block(new_tab(session));
    let outcome = Outcome::Finished { ok: true };
    let old = creator(OUTSIDE, 3);
    for op in [
        open(announced("new"), detached(INTAKE)),
        open(announced("talk"), detached(INTAKE)),
        Op::Rebind {
            block: talk,
            bound_to: Some(other),
            runs_in: None,
        },
        Op::SetActsFor {
            block: talk,
            acts_for: Role::Shared,
        },
        Op::RunStarted {
            block: talk,
            run,
            generation: generation(3),
            proc: None,
        },
        Op::RunResumed {
            block: talk,
            run,
            generation: generation(3),
            proc: None,
        },
        Op::RunEnded {
            block: talk,
            run,
            outcome,
            why: None,
        },
        Op::RunLost { block: talk, run },
        Op::RunSaved {
            block: talk,
            run,
            digest: None,
        },
        Op::Withdraw {
            block: talk,
            why: Withdrawn::NotShared,
        },
        Op::BlockRename {
            block: talk,
            name: None,
            apart: None,
        },
    ] {
        assert_eq!(
            host.try_as(&old, op.clone()).unwrap_err(),
            Refusal::NotTheOwner,
            "{op:?}"
        );
    }
}

#[test]
fn two_live_registrations_each_have_their_own_runs() {
    let mut host = Host::new();
    let live = [generation(3), generation(4)].into();
    host.creators.insert(OUTSIDE.parse().unwrap(), live);
    let announce = |host: &mut Host, by, id| {
        let done = host.try_as(&creator(OUTSIDE, by), open(announced(id), detached(INTAKE)));
        done.unwrap().reply.blocks[0].block
    };
    let (three, four) = (
        announce(&mut host, 3, "three"),
        announce(&mut host, 4, "four"),
    );
    let held = |block| {
        host.model
            .block(block)
            .unwrap()
            .run
            .as_ref()
            .unwrap()
            .generation
    };
    assert_eq!((held(three), held(four)), (generation(3), generation(4)));
    let end = |host: &Host, block| Op::RunEnded {
        block,
        run: host.run(block),
        outcome: Outcome::Finished { ok: true },
        why: None,
    };
    let theirs = end(&host, four);
    assert_eq!(
        host.try_as(&creator(OUTSIDE, 3), theirs).unwrap_err(),
        Refusal::NotTheOwner
    );
    // And silently taken by none of the others.
    let run = host.run(four);
    let generation3 = generation(3);
    let held = Refusal::HeldElsewhere {
        block: four,
        generation: generation(4),
    };
    let resumed = Op::RunResumed {
        block: four,
        run,
        generation: generation3,
        proc: None,
    };
    let started = Op::RunStarted {
        block: four,
        run,
        generation: generation3,
        proc: None,
    };
    let announced = open(announced("four"), detached(INTAKE));
    for op in [announced, resumed, started] {
        let refused = host.try_as(&creator(OUTSIDE, 3), op).unwrap_err();
        assert_eq!(refused, held);
    }
    // Nor by a newer one.
    let newer = Op::RunResumed {
        block: three,
        run: host.run(three),
        generation: generation(4),
        proc: None,
    };
    let refused = host.try_as(&creator(OUTSIDE, 4), newer).unwrap_err();
    let by_three = Refusal::HeldElsewhere {
        block: three,
        generation: generation3,
    };
    assert_eq!(refused, by_three);
    let withdraw = Op::Withdraw {
        block: four,
        why: Withdrawn::NotShared,
    };
    assert_eq!(
        host.try_as(&creator(OUTSIDE, 3), withdraw).unwrap_err(),
        held
    );
    let own = end(&host, three);
    host.try_as(&creator(OUTSIDE, 3), own).unwrap();
}

#[test]
fn a_cut_between_start_and_answer_does_not_leave_it_starting() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.open(new_block(LOCAL), new_tab(session));
    let run = host.run(a);
    host.register(LOCAL, 4);
    let resumed = Op::RunResumed {
        block: a,
        run,
        generation: generation(4),
        proc: None,
    };
    host.try_as(&creator(LOCAL, 4), resumed).unwrap();
    let state = |host: &Host| host.model.block(a).unwrap().run.as_ref().unwrap().state;
    assert_eq!(state(&host), RunState::Running);
    // Said again, it may add the process, and takes nothing back.
    let proc = |pid| phux_core::ProcIdentity {
        pid,
        pgid: pid,
        start_raw: 1,
        boot_id: [7; 16],
    };
    let started = |pid| Op::RunStarted {
        block: a,
        run,
        generation: generation(4),
        proc: Some(proc(pid)),
    };
    host.try_as(&creator(LOCAL, 4), started(1)).unwrap();
    host.ok(Op::StopRun {
        block: a,
        run,
        force: false,
    });
    host.try_as(&creator(LOCAL, 4), started(2)).unwrap();
    assert_eq!(state(&host), RunState::Stopping);
    let known = host
        .model
        .block(a)
        .unwrap()
        .run
        .as_ref()
        .unwrap()
        .proc
        .as_ref()
        .unwrap()
        .known;
    assert_eq!(known, proc(1));
}

#[test]
fn announcing_again_after_registering_anew_takes_the_run_back() {
    let mut host = Host::new();
    let operation = host.operation();
    let op = open(announced("talk"), detached(INTAKE));
    let command = phux_core::block::Command { operation, op };
    let first = host.send(&creator(OUTSIDE, 3), &command).unwrap();
    assert!(first.transition.receipt.is_none(), "it is a report");
    let talk = first.reply.blocks[0].block;
    // The answer was lost with the connection, so it is sent again.
    host.register(OUTSIDE, 4);
    let again = host.send(&creator(OUTSIDE, 4), &command).unwrap();
    assert!(!again.replayed);
    let run = host.model.block(talk).unwrap().run.as_ref().unwrap();
    assert_eq!(run.generation, generation(4));
    let nameless = NewBlock {
        external: None,
        ..announced("talk")
    };
    let nameless = open(nameless, detached(INTAKE));
    assert!(matches!(
        host.try_as(&creator(OUTSIDE, 4), nameless),
        Err(Refusal::Invalid(_))
    ));
}

#[test]
fn a_remote_run_further_on_replaces_one_that_never_started() {
    let mut host = Host::new();
    let session = host.work();
    let far = host.remote(false, new_tab(session));
    let run = phux_core::block::RunId(4);
    host.report(Op::RunStarted {
        block: far,
        run,
        generation: generation(7),
        proc: None,
    });
    assert_eq!(host.run(far), run);
    let late = Op::RunStarted {
        block: far,
        run: run.next(),
        generation: generation(7),
        proc: None,
    };
    assert!(
        host.try_as(&phux_core::block::Caller::server(), late)
            .is_err(),
        "that one runs"
    );
    host.ok(close(CloseTarget::Block(far), 0));
}

#[test]
fn a_pending_stop_is_not_taken_from_who_must_heed_it() {
    let mut host = Host::new();
    let live = [generation(3), generation(4)].into();
    host.creators.insert(OUTSIDE.parse().unwrap(), live);
    let four = creator(OUTSIDE, 4);
    let talk = host.try_as(&four, open(announced("talk"), detached(INTAKE)));
    let talk = talk.unwrap().reply.blocks[0].block;
    let run = host.run(talk);
    host.ok(close(CloseTarget::Block(talk), 0));
    let started = |generation| Op::RunStarted {
        block: talk,
        run,
        generation,
        proc: None,
    };
    let resumed = |generation| Op::RunResumed {
        block: talk,
        run,
        generation,
        proc: None,
    };
    let held = Refusal::HeldElsewhere {
        block: talk,
        generation: generation(4),
    };
    let three = creator(OUTSIDE, 3);
    let withdraw = Op::Withdraw {
        block: talk,
        why: Withdrawn::NotShared,
    };
    for op in [started(generation(3)), resumed(generation(3)), withdraw] {
        assert_eq!(host.try_as(&three, op).unwrap_err(), held);
    }
    // Once that one is gone, whoever still has it may say so.
    host.register(OUTSIDE, 5);
    let five = creator(OUTSIDE, 5);
    host.try_as(&five, resumed(generation(5))).unwrap();
    assert_eq!(
        host.model.stops().next().unwrap().run.generation,
        generation(5)
    );
}

#[test]
fn a_lost_run_is_anyones_to_take_back() {
    let mut host = Host::new();
    let live = [generation(3), generation(4)].into();
    host.creators.insert(OUTSIDE.parse().unwrap(), live);
    let talk = open(announced("talk"), detached(INTAKE));
    let made = host.try_as(&creator(OUTSIDE, 3), talk.clone()).unwrap();
    let block = made.reply.blocks[0].block;
    let run = host.run(block);
    host.report(Op::RunLost { block, run });
    host.try_as(&creator(OUTSIDE, 4), talk).unwrap();
    let run = host.model.block(block).unwrap().run.as_ref().unwrap();
    assert_eq!(run.generation, generation(4));
}

#[test]
fn a_start_nobody_confirmed_is_asked_of_the_next_registration() {
    let mut host = Host::new();
    let session = host.work();
    // What runs in the server's hands may have started unseen.
    let shell = host.open(new_block(LOCAL), new_tab(session));
    host.facts.ends_with = EndsWith::Creator;
    let asked = host.open(new_block(LOCAL), new_tab(session));
    let run = host.run(asked);
    let again = |n| Op::StartAgain {
        block: asked,
        run,
        generation: generation(n),
    };
    let held = Refusal::HeldElsewhere {
        block: asked,
        generation: generation(3),
    };
    let server = Caller::server();
    // The one that was asked is still there.
    let both = [generation(3), generation(4)].into();
    host.creators.insert(LOCAL.parse().unwrap(), both);
    assert_eq!(host.try_as(&server, again(4)).unwrap_err(), held);
    host.register(LOCAL, 4);
    assert_eq!(
        host.refused(again(4)),
        Refusal::NotTheOwner,
        "not for a person"
    );
    let away = Refusal::CreatorAway(LOCAL.parse().unwrap());
    assert_eq!(host.try_as(&server, again(5)).unwrap_err(), away);
    assert_eq!(
        host.try_as(&server, again(3)).unwrap_err(),
        Refusal::NotTheOwner,
        "not newer"
    );

    let unseen = Op::StartAgain {
        block: shell,
        run: host.run(shell),
        generation: generation(4),
    };
    let refused = host.try_as(&server, unseen).unwrap_err();
    assert_eq!(refused, Refusal::Uncertain(shell));

    let told = host.report(again(4));
    assert!(matches!(
        &told.effects[..],
        [Effect::Start { block, run: same, generation: to }]
            if block.block == asked && *same == run && *to == generation(4)
    ));
    let failed = Op::RunEnded {
        block: asked,
        run,
        outcome: Outcome::NotStarted {
            stage: "exec".to_owned(),
            errno: None,
        },
        why: Some("there is none".to_owned()),
    };
    // So the one that was asked now can say that it failed.
    host.try_as(&creator(LOCAL, 4), failed).unwrap();
    let block = host.model.block(asked).unwrap();
    assert_eq!(block.run.as_ref().unwrap().state, RunState::Failed);
    let stale = Refusal::Stale { current: Some(run) };
    assert_eq!(host.try_as(&server, again(5)).unwrap_err(), stale);
}

#[test]
fn a_proven_registration_takes_its_run_from_an_outsider() {
    let mut host = Host::new();
    let session = host.work();
    // 3 announced it and went away, 4 took it, and 5 proves that it is 3's.
    let talk = host.announce(announced("talk"), detached(session));
    let run = host.run(talk);
    host.register(OUTSIDE, 4);
    let resumed = |n| Op::RunResumed {
        block: talk,
        run,
        generation: generation(n),
        proc: None,
    };
    host.try_as(&creator(OUTSIDE, 4), resumed(4)).unwrap();
    let both = [generation(4), generation(5)].into();
    host.creators.insert(OUTSIDE.parse().unwrap(), both);
    let held = |n| Refusal::HeldElsewhere {
        block: talk,
        generation: generation(n),
    };
    let five = creator(OUTSIDE, 5);
    assert_eq!(host.try_as(&five, resumed(5)).unwrap_err(), held(4));

    let hand = |n| Op::HandOver {
        block: talk,
        run,
        generation: generation(n),
    };
    let server = Caller::server();
    for caller in [five.clone(), creator(OUTSIDE, 4), super::host::owner()] {
        let refused = host.try_as(&caller, hand(5)).unwrap_err();
        assert_eq!(refused, Refusal::NotTheOwner, "only the server knows");
    }
    let away = Refusal::CreatorAway(OUTSIDE.parse().unwrap());
    assert_eq!(host.try_as(&server, hand(6)).unwrap_err(), away);
    assert_eq!(
        host.try_as(&server, hand(4)).unwrap_err(),
        Refusal::NotTheOwner
    );
    let done = host.report(hand(5));
    assert!(done.effects.is_empty());
    host.try_as(&five, resumed(5)).unwrap();
    let four = creator(OUTSIDE, 4);
    assert_eq!(host.try_as(&four, resumed(4)).unwrap_err(), held(5));

    // The same for what must stop and has no block any more.
    host.ok(close(CloseTarget::Block(talk), 0));
    let both = [generation(5), generation(6)].into();
    host.creators.insert(OUTSIDE.parse().unwrap(), both);
    let told = host.report(hand(6));
    assert!(matches!(
        &told.effects[..],
        [Effect::Stop { generation: to, .. }] if *to == generation(6)
    ));
    let ended = Op::RunEnded {
        block: talk,
        run,
        outcome: Outcome::Finished { ok: true },
        why: None,
    };
    host.try_as(&creator(OUTSIDE, 6), ended).unwrap();
    assert_eq!(host.model.stops().count(), 0);

    let asked = host.open(new_block(LOCAL), new_tab(session));
    let live = host.creators.get_mut(&LOCAL.parse().unwrap()).unwrap();
    live.insert(generation(4));
    let starting = Op::HandOver {
        block: asked,
        run: host.run(asked),
        generation: generation(4),
    };
    let refused = host.try_as(&server, starting).unwrap_err();
    assert!(matches!(refused, Refusal::Invalid(_)));
}
