//! A program whose block is gone is remembered until it has ended.

use phux_core::ProcIdentity;
use phux_core::block::{
    BlockKey, Caller, CloseTarget, CreatorGeneration, Delta, Effect, Fate, NewBlock, OnEnd, Op,
    Outcome, PendingStop, PlaceAt, Refusal, RunId, RunState, Side, StartNow, Withdrawn,
};

use super::host::{
    Host, LOCAL, OUTSIDE, announced, beside, close, creator, detached, new_block, new_tab,
};
use crate::support::{FAR, HOST, INTAKE};

const PROC: ProcIdentity = ProcIdentity {
    pid: 4242,
    pgid: 4242,
    start_raw: 1,
    boot_id: [7; 16],
};

fn pending(host: &Host) -> Vec<(BlockKey, RunId)> {
    host.model
        .stops()
        .map(|stop| (stop.block, stop.run.id))
        .collect()
}

const fn ended(block: BlockKey, run: RunId) -> Op {
    let outcome = Outcome::Finished { ok: true };
    Op::RunEnded {
        block,
        run,
        outcome,
        why: None,
    }
}

#[test]
fn a_program_can_not_run_on_unseen_after_a_crash() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.open(new_block(LOCAL), new_tab(session));
    let run = host.run(a);
    let generation = CreatorGeneration(3);
    host.report(Op::RunStarted {
        block: a,
        run,
        generation,
        proc: Some(PROC),
    });
    let child = NewBlock {
        bound_to: Some(a),
        ..new_block(LOCAL)
    };
    let child = host.open(child, detached(session));
    let asked = host.ok(close(CloseTarget::Block(a), 5000)).operation;
    assert!(pending(&host).is_empty(), "it can still be undone");
    let landed = host.expire(asked);
    // The record goes, and what is still to be done is in the same commit.
    let stops: Vec<PendingStop> = host.model.stops().cloned().collect();
    assert_eq!(stops.len(), 2);
    for stop in &stops {
        assert!(landed.effects.contains(&stop.effect(HOST)));
        assert_eq!(stop.close, asked, "the request, not its expiry");
        assert_eq!(stop.bound_to, (stop.block == child).then_some(a));
    }
    let own = stops.iter().find(|stop| stop.block == a).unwrap();
    assert!(matches!(
        own.effect(HOST),
        Effect::Stop {
            proc: Some(PROC),
            force: false,
            ..
        }
    ));

    // A server that starts after a crash finds both.
    let later = phux_core::InstanceId::from_bytes([2; 16]);
    let found: Vec<_> = host
        .model
        .after_restart(later)
        .map(|(key, _, fate)| (key, fate))
        .collect();
    assert!(found.contains(&(a, Fate::Ask(PROC))) && found.contains(&(child, Fate::Lost)));

    // Lost sight of, but its process is known: still something to end.
    host.report(Op::RunLost { block: a, run });
    assert_eq!(host.model.stops().count(), 2);
    host.report(ended(a, run));
    let child_run = stops
        .iter()
        .find(|stop| stop.block == child)
        .unwrap()
        .run
        .id;
    assert_eq!(pending(&host), [(child, child_run)]);
    // Nobody holds this one and nothing says where to look.
    host.report(Op::RunLost {
        block: child,
        run: child_run,
    });
    assert!(pending(&host).is_empty());
    let again = host.try_as(&Caller::server(), ended(a, run));
    assert!(again.is_err(), "there is nothing left to end");
}

#[test]
fn a_creator_that_returns_is_told_again_to_stop() {
    let mut host = Host::new();
    let talk = host.announce(announced("talk"), detached(INTAKE));
    let run = host.run(talk);
    host.ok(close(CloseTarget::Block(talk), 0));
    host.register(OUTSIDE, 4);
    let four = creator(OUTSIDE, 4);
    let generation = CreatorGeneration(4);
    let resumed = Op::RunResumed {
        block: talk,
        run,
        generation,
        proc: None,
    };
    let told = host.try_as(&four, resumed).unwrap();
    let [
        Effect::Stop {
            generation: told, ..
        },
    ] = &told.effects[..]
    else {
        panic!("{:?}", told.effects);
    };
    assert_eq!(*told, generation);
    assert_eq!(
        host.try_as(&creator(LOCAL, 3), ended(talk, run))
            .unwrap_err(),
        Refusal::NotTheOwner
    );
    host.try_as(&four, ended(talk, run)).unwrap();
    assert!(pending(&host).is_empty());
}

#[test]
fn what_goes_with_a_block_that_ended_is_remembered_too() {
    let mut host = Host::new();
    let session = host.work();
    let parent = host.block(new_tab(session));
    let child = NewBlock {
        bound_to: Some(parent),
        ..new_block(LOCAL)
    };
    let child = host.open(child, detached(session));
    let run = host.run(child);
    host.ended(parent, Outcome::Exited { code: 0 });
    assert_eq!(pending(&host), [(child, run)]);
    let stop = host.model.stops().next().unwrap();
    assert_eq!(
        (stop.bound_to, stop.run.state),
        (Some(parent), RunState::Starting)
    );
    // It started just before it heard: it is told again.
    let generation = CreatorGeneration(3);
    let late = Op::RunStarted {
        block: child,
        run,
        generation,
        proc: Some(PROC),
    };
    let told = host.report(late);
    assert!(matches!(
        told.effects[..],
        [Effect::Stop {
            proc: Some(PROC),
            ..
        }]
    ));
}

#[test]
fn a_run_not_known_to_be_over_keeps_its_number() {
    let mut host = Host::new();
    let relayed = Caller {
        evidence: phux_core::block::Evidence::Relayed { by: FAR },
        ..super::host::owner()
    };
    let key = Some(crate::support::block_key(0xfe));
    let keyed = || {
        super::host::open(
            NewBlock {
                key,
                ..new_block(LOCAL)
            },
            detached(INTAKE),
        )
    };
    let first = host.try_as(&relayed, keyed()).unwrap().reply.blocks[0].block;
    let run = host.run(first);
    host.ok(close(CloseTarget::Block(first), 0));
    let second = host.try_as(&relayed, keyed()).unwrap();
    assert!(
        second
            .transition
            .deltas
            .contains(&Delta::DropTombstone(first))
    );
    assert_eq!(host.run(first), run.next());
    host.report(ended(first, run));
    assert!(
        host.model.block(first).is_some(),
        "the first life's end is not the second's"
    );
    assert!(pending(&host).is_empty());
}

#[test]
fn a_close_elsewhere_keeps_how_it_was_asked() {
    let mut host = Host::new();
    let session = host.work();
    let far = host.remote(false, new_tab(session));
    let forced = |undo_for_ms| Op::Close {
        target: CloseTarget::Block(far),
        undo_for_ms,
        only_if_empty: false,
        force: true,
    };
    let asked = host.ok(forced(5000)).operation;
    let landed = host.expire(asked);
    let tell = Effect::Tell {
        host: FAR,
        block: far,
        close: asked,
        force: true,
    };
    assert_eq!(landed.effects, [tell]);
    let owed = host.model.owed().next().unwrap();
    assert_eq!((owed.close, owed.force), (asked, true));
    // An answer to an earlier close settles nothing.
    let settle = |close| Op::OwedSettled {
        host: FAR,
        block: far,
        close,
    };
    let early = settle(phux_core::OperationId::from_bytes([9; 16]));
    assert!(host.try_as(&Caller::server(), early).is_err());
    host.report(settle(asked));
}

#[test]
fn a_borrowed_block_nobody_told_us_about_may_be_running() {
    let mut host = Host::new();
    let session = host.work();
    let far = host.remote(true, new_tab(session));
    let empty = Op::Close {
        target: CloseTarget::Block(far),
        undo_for_ms: 0,
        only_if_empty: true,
        force: false,
    };
    assert_eq!(host.refused(empty), Refusal::StillRunning(far));
    let expected = host.model.block(far).unwrap().revision;
    let again = Op::RunAgain {
        block: far,
        expected,
        options_digest: None,
    };
    assert_eq!(host.refused(again), Refusal::Uncertain(far));
}

#[test]
fn a_store_hears_what_to_keep_beside_a_block() {
    let mut host = Host::new();
    let session = host.work();
    let kept = NewBlock {
        on_end: OnEnd::Keep,
        ..new_block(LOCAL)
    };
    let opened = host.ok(super::host::open(kept.clone(), new_tab(session)));
    let key = opened.reply.blocks[0].block;
    let deltas = opened.transition.deltas;
    assert!(deltas.contains(&Delta::PutOptions(key, kept.options_digest)));
    assert!(
        !deltas.contains(&Delta::DropTombstone(key)),
        "a new key was never here"
    );
    host.started(key);
    let run = host.run(key);
    let saved = |run, digest| Op::RunSaved {
        block: key,
        run,
        digest,
    };
    let put = host.report(saved(run, Some([3; 32])));
    assert_eq!(put.transition.deltas, [Delta::PutSaved(key, [3; 32])]);
    assert!(
        host.try_as(&Caller::server(), saved(run.next(), None))
            .is_err()
    );

    // It exited: the way back goes in the same commit.
    let done = host.ended(key, Outcome::Exited { code: 0 });
    assert!(done.transition.deltas.contains(&Delta::DropSaved(key)));
    let expected = host.model.block(key).unwrap().revision;
    let options_digest = Some([8; 32]);
    let again = host.ok(Op::RunAgain {
        block: key,
        expected,
        options_digest,
    });
    assert!(
        again
            .transition
            .deltas
            .contains(&Delta::PutOptions(key, [8; 32]))
    );
    let killed = host.ended(key, Outcome::Signaled { signal: 9 });
    assert!(!killed.transition.deltas.contains(&Delta::DropSaved(key)));

    // Announcing again brings no options.
    let talk = host.announce(announced("talk"), beside(key, Side::Left));
    let told = host.try_as(
        &creator(OUTSIDE, 3),
        super::host::open(announced("talk"), detached(INTAKE)),
    );
    let told = told.unwrap().transition.deltas;
    assert!(
        !told
            .iter()
            .any(|delta| matches!(delta, Delta::PutOptions(..)))
    );
    let at = PlaceAt::Stack { with: talk };
    let later = NewBlock {
        start: StartNow::Later,
        ..new_block(LOCAL)
    };
    host.open(later, at);
}

#[test]
fn what_is_bound_to_a_block_elsewhere_is_ended_there() {
    for withdrawn in [false, true] {
        let mut host = Host::new();
        let session = host.work();
        let parent = host.remote(false, new_tab(session));
        let child = NewBlock {
            bound_to: Some(parent),
            ..new_block(LOCAL)
        };
        let opened = host.ok(Op::Open {
            block: Box::new(child),
            at: detached(session),
            on: Some(FAR),
        });
        let child = opened.reply.blocks[0].block;
        let borrowed = NewBlock {
            bound_to: Some(parent),
            key: Some(crate::support::block_key(0xfe)),
            borrow: true,
            ..new_block(LOCAL)
        };
        let borrowed = host.ok(Op::Open {
            block: Box::new(borrowed),
            at: detached(session),
            on: Some(FAR),
        });
        let borrowed = borrowed.reply.blocks[0].block;
        let gone = if withdrawn {
            host.report(Op::Withdraw {
                block: parent,
                why: Withdrawn::NotShared,
            })
        } else {
            host.ended(parent, Outcome::Exited { code: 0 })
        };
        let told: Vec<_> = gone.effects.iter().collect();
        assert!(
            matches!(told[..], [Effect::Tell { host: FAR, block, .. }] if *block == child),
            "{told:?}"
        );
        assert_eq!(host.model.stops().count(), 0);
        let owed: Vec<_> = host.model.owed().map(|owed| owed.block).collect();
        assert_eq!(owed, [child], "one that already lived there goes on");
        assert!(host.model.block(borrowed).is_none());
    }
}
