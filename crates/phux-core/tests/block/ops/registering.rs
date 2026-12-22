//! Which registrations of a creator are heard.

use phux_core::block::{
    CloseTarget, CreatorGeneration, NewBlock, OnEnd, Op, Outcome, Refusal, Role, RunState,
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
        },
        Op::RunLost { block: talk, run },
        Op::RunSaved {
            block: talk,
            run,
            digest: None,
        },
        Op::Withdraw { block: talk },
        Op::BlockRename {
            block: talk,
            name: None,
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
    };
    let theirs = end(&host, four);
    assert_eq!(
        host.try_as(&creator(OUTSIDE, 3), theirs).unwrap_err(),
        Refusal::NotTheOwner
    );
    let withdraw = Op::Withdraw { block: four };
    assert_eq!(
        host.try_as(&creator(OUTSIDE, 3), withdraw).unwrap_err(),
        Refusal::NotTheOwner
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
