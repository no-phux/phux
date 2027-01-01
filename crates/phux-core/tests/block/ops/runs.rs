//! Runs: started, reported, taken back, started again.

use phux_core::block::{
    Caller, CreatorGeneration, Delta, Effect, EndsWith, Facts, Fate, NewBlock, OnEnd, Op, Outcome,
    PlaceAt, Refusal, RunState, StartNow, Why,
};
use phux_core::{InstanceId, ProcIdentity};

use super::host::{
    Host, LOCAL, OUTSIDE, OUTSIDE_FACTS, SERVER, announced, close, creator, detached, new_block,
    new_tab, open, stopped,
};
use crate::support::INTAKE;

const LATER: InstanceId = InstanceId::from_bytes([2; 16]);

const PROC: ProcIdentity = ProcIdentity {
    pid: 4242,
    pgid: 4242,
    start_raw: 1,
    boot_id: [7; 16],
};

fn state(host: &Host, block: phux_core::block::BlockKey) -> RunState {
    host.model.block(block).unwrap().run.as_ref().unwrap().state
}

#[test]
fn a_standalone_agent_is_not_lost_after_a_restart() {
    let mut host = Host::new();
    let agent = host.announce(announced("talk"), detached(INTAKE));
    let run = host.run(agent);
    // The server restarts. The agent lives elsewhere and has no process
    // phux could look for.
    host.server = LATER;
    let fates: Vec<_> = host.model.after_restart(LATER).collect();
    assert_eq!(fates, [(agent, run, Fate::Stays)]);
    assert_eq!(state(&host, agent), RunState::Running);

    // Its creator comes back under a new registration and takes the run.
    host.register(OUTSIDE, 4);
    let resumed = |generation| Op::RunResumed {
        block: agent,
        run,
        generation: CreatorGeneration(generation),
        proc: None,
    };
    let old = host.try_as(&creator(OUTSIDE, 3), resumed(4)).unwrap_err();
    assert_eq!(old, Refusal::NotTheOwner);
    host.try_as(&creator(OUTSIDE, 4), resumed(4)).unwrap();
    assert_eq!(host.model.after_restart(LATER).count(), 0);
    // The old registration can't end it any more.
    let ended = Op::RunEnded {
        block: agent,
        run,
        outcome: Outcome::Finished { ok: true },
        why: None,
    };
    let old = host
        .try_as(&creator(OUTSIDE, 3), ended.clone())
        .unwrap_err();
    assert_eq!(old, Refusal::NotTheOwner);

    // Even lost, it is not stuck: it can be taken back, or closed.
    host.report(Op::RunLost { block: agent, run });
    host.try_as(&creator(OUTSIDE, 4), resumed(4)).unwrap();
    assert_eq!(state(&host, agent), RunState::Running);
    host.try_as(&creator(OUTSIDE, 4), ended).unwrap();
    assert!(host.model.block(agent).is_none());
}

#[test]
fn a_restart_judges_each_run_by_where_it_lived() {
    let mut host = Host::new();
    let session = host.work();
    let known = host.open(new_block(LOCAL), new_tab(session));
    let run = host.run(known);
    let generation = CreatorGeneration(3);
    host.report(Op::RunStarted {
        block: known,
        run,
        generation,
        proc: Some(PROC),
    });
    let inside = host.block(new_tab(session));
    let starting = host.open(new_block(LOCAL), new_tab(session));
    let far = host.remote(false, new_tab(session));
    host.facts = Facts {
        ends_with: EndsWith::Creator,
        ..OUTSIDE_FACTS
    };
    let theirs = host.open(new_block(LOCAL), new_tab(session));
    let over = host.block(new_tab(session));
    host.ended(over, Outcome::Exited { code: 0 });

    let fates: Vec<_> = host
        .model
        .after_restart(LATER)
        .map(|(key, _, fate)| (key, fate))
        .collect();
    let expected = [
        (known, Fate::Ask(PROC)),
        (inside, Fate::Ended),
        (starting, Fate::Lost),
        (theirs, Fate::Stays),
        (far, Fate::Stays),
    ];
    assert_eq!(fates, expected);
    assert_eq!(host.model.after_restart(SERVER).count(), 0);
    let gone: Vec<_> = host.model.ended_with(&LOCAL.parse().unwrap()).collect();
    assert_eq!(gone, [(theirs, host.run(theirs))]);
}

#[test]
fn a_run_carries_the_server_and_registration_that_started_it() {
    let mut host = Host::new();
    let session = host.work();
    let opened = host.ok(open(new_block(LOCAL), new_tab(session)));
    let key = opened.reply.blocks[0].block;
    let run = host.model.block(key).unwrap().run.clone().unwrap();
    assert_eq!((run.server, run.generation), (SERVER, CreatorGeneration(3)));
    let [
        Effect::Start {
            block, generation, ..
        },
    ] = &opened.effects[..]
    else {
        panic!("{:?}", opened.effects);
    };
    assert_eq!((block.block, *generation), (key, CreatorGeneration(3)));

    let away = LOCAL.parse().unwrap();
    host.creators.remove(&away);
    let refused = host.refused(open(new_block(LOCAL), new_tab(session)));
    assert_eq!(refused, Refusal::CreatorAway(away));
    let later = NewBlock {
        start: StartNow::Later,
        ..new_block(LOCAL)
    };
    let later = host.open(later, new_tab(session));
    assert!(host.model.block(later).unwrap().run.is_none());
}

#[test]
fn a_kept_block_runs_again_and_keeps_its_past() {
    let mut host = Host::new();
    let session = host.work();
    let kept = NewBlock {
        on_end: OnEnd::Keep,
        ..new_block(LOCAL)
    };
    let key = host.open(kept, new_tab(session));
    host.started(key);
    let again = |host: &Host| Op::RunAgain {
        block: key,
        expected: host.model.block(key).unwrap().revision,
        options_digest: None,
    };
    let early = again(&host);
    assert_eq!(host.refused(early), Refusal::StillRunning(key));
    let run = host.run(key);
    host.report(Op::RunLost { block: key, run });
    let lost = again(&host);
    assert_eq!(host.refused(lost), Refusal::Uncertain(key));
    host.ended(key, Outcome::Exited { code: 1 });
    let mut stale = again(&host);
    if let Op::RunAgain { expected, .. } = &mut stale {
        *expected = phux_core::Revision(1);
    }
    assert!(matches!(host.refused(stale), Refusal::Conflict { .. }));
    let good = again(&host);
    let started = host.ok(good);
    let past = started
        .transition
        .deltas
        .iter()
        .find_map(|delta| match delta {
            Delta::PastRun(block, run) => Some((*block, run.id, run.state)),
            _ => None,
        });
    assert_eq!(past, Some((key, run, RunState::Ended)));
    assert_eq!(host.run(key), run.next());
    assert_eq!(state(&host, key), RunState::Starting);
}

#[test]
fn an_end_nobody_would_understand_keeps_the_block() {
    let mut host = Host::new();
    let session = host.work();
    let failed = host.open(new_block(LOCAL), new_tab(session));
    let outcome = Outcome::NotStarted {
        stage: "exec".to_owned(),
        errno: Some(2),
    };
    host.ended(failed, outcome);
    assert_eq!(state(&host, failed), RunState::Failed);
    let unseen = host.block(new_tab(session));
    host.ended(unseen, Outcome::Unobserved);
    assert_eq!(state(&host, unseen), RunState::Ended);
    // What is bound to a block goes when its end takes it.
    let parent = host.block(new_tab(session));
    let child = NewBlock {
        bound_to: Some(parent),
        ..new_block(LOCAL)
    };
    let child = host.open(child, detached(session));
    assert_eq!(
        stopped(&host.ended(parent, Outcome::Exited { code: 0 })),
        [child]
    );
    assert!(host.model.block(child).is_none());
    // Nobody could look at this one, or start it again.
    host.facts = Facts {
        placeable: false,
        can_run_again: false,
        ..host.facts
    };
    let hidden = host.open(new_block(LOCAL), detached(session));
    host.ended(hidden, Outcome::Unobserved);
    assert!(host.model.block(hidden).is_none());
}

#[test]
fn an_ended_conversation_it_kept_can_go_on() {
    let mut host = Host::new();
    let kept = NewBlock {
        on_end: OnEnd::Keep,
        ..announced("talk")
    };
    let talk = host.announce(kept.clone(), detached(INTAKE));
    host.ended(talk, Outcome::Finished { ok: true });
    let outside = creator(OUTSIDE, 3);
    let start = |run| Op::RunStarted {
        block: talk,
        run: phux_core::block::RunId(run),
        generation: CreatorGeneration(3),
        proc: None,
    };
    let once = host.model.block(talk).unwrap().revision;
    let by_phux = Op::RunAgain {
        block: talk,
        expected: once,
        options_digest: None,
    };
    assert_eq!(host.refused(by_phux), Refusal::OnlyOnce(talk));
    for wrong in [1, 3] {
        assert!(matches!(
            host.try_as(&outside, start(wrong)),
            Err(Refusal::Stale { .. })
        ));
    }
    // The server starts nothing by itself on a creator's behalf.
    assert!(host.try_as(&Caller::server(), start(2)).is_err());
    host.try_as(&outside, start(2)).unwrap();
    assert_eq!(state(&host, talk), RunState::Running);
    assert!(matches!(
        host.try_as(&outside, start(3)),
        Err(Refusal::Stale { .. })
    ));
    // Announcing it does the same.
    host.ended(talk, Outcome::Finished { ok: true });
    assert_eq!(host.announce(kept, detached(INTAKE)), talk);
    assert_eq!(host.run(talk).get(), 3);
}

#[test]
fn a_stopping_run_that_is_resumed_is_still_stopping() {
    let mut host = Host::new();
    let talk = host.announce(announced("talk"), detached(INTAKE));
    let run = host.run(talk);
    host.ok(Op::StopRun {
        block: talk,
        run,
        force: false,
    });
    let again = host.ok(Op::StopRun {
        block: talk,
        run,
        force: true,
    });
    assert!(matches!(
        again.effects[..],
        [Effect::Stop { force: true, .. }]
    ));
    let generation = CreatorGeneration(3);
    let resumed = Op::RunResumed {
        block: talk,
        run,
        generation,
        proc: Some(PROC),
    };
    host.try_as(&creator(OUTSIDE, 3), resumed).unwrap();
    assert_eq!(state(&host, talk), RunState::Stopping);
    host.announce(announced("talk"), detached(INTAKE));
    assert_eq!(state(&host, talk), RunState::Stopping);
}

#[test]
fn announcing_again_updates_only_what_the_creator_may() {
    let mut host = Host::new();
    let session = host.work();
    let talk = host.announce(announced("talk"), detached(INTAKE));
    host.ok(Op::Place {
        block: talk,
        at: new_tab(session),
    });
    let before = host.model.block(talk).unwrap().clone();
    let renamed = NewBlock {
        name: Some("release".to_owned()),
        acts_for: Some(phux_core::block::Role::Shared),
        ..announced("talk")
    };
    assert_eq!(host.announce(renamed, detached(INTAKE)), talk);
    let after = host.model.block(talk).unwrap();
    assert_eq!(after.name.as_deref(), Some("release"));
    assert_eq!(after.acts_for, phux_core::block::ActsFor::Shared.into());
    assert_eq!((after.session, after.alias), (before.session, before.alias));
    assert_eq!(after.started_by, before.started_by);
    assert_eq!(host.tab(talk), host.model.session(session).unwrap().tabs[0]);
    // Someone else asking for it gets the block that is there.
    let asked = NewBlock {
        start: StartNow::Yes,
        ..announced("talk")
    };
    let found = host.ok(open(asked, new_tab(session)));
    assert_eq!(found.reply.blocks[0].block, talk);
    assert!(!found.reply.made && found.effects.is_empty());
    let mine = open(announced("other"), detached(INTAKE));
    assert_eq!(host.refused(mine), Refusal::NotTheOwner);
}

#[test]
fn a_conversation_moves_to_the_block_it_resumed_in() {
    let mut host = Host::new();
    let session = host.work();
    let old = host.block(new_tab(session));
    let bound = NewBlock {
        bound_to: Some(old),
        runs_in: Some(phux_core::block::BlockRef {
            host: crate::support::HOST,
            block: old,
        }),
        ..announced("talk")
    };
    let why = Why::ShownWith { block: old };
    let talk = host.announce(bound, PlaceAt::Detached { session, why });
    let sub = NewBlock {
        bound_to: Some(talk),
        ..announced("sub")
    };
    let sub = host.announce(sub, detached(session));
    let elsewhere = host.session(
        "elsewhere",
        phux_core::SessionLifetime::Persistent,
        Vec::new(),
    );
    let new = host.block(new_tab(elsewhere));
    let rebind = |to: phux_core::block::BlockKey| Op::Rebind {
        block: talk,
        bound_to: Some(to),
        runs_in: Some(phux_core::block::BlockRef {
            host: crate::support::HOST,
            block: to,
        }),
    };
    assert_eq!(host.refused(rebind(new)), Refusal::NotTheOwner);
    let outside = creator(OUTSIDE, 3);
    host.try_as(&outside, rebind(new)).unwrap();
    let moved = host.model.block(talk).unwrap();
    assert_eq!((moved.session, moved.bound_to), (elsewhere, Some(new)));
    assert_eq!(host.model.block(sub).unwrap().session, elsewhere);
    assert_eq!(host.model.position(talk), Some((host.tab(new), new)));
    host.ok(close(phux_core::block::CloseTarget::Block(old), 0));
    assert!(host.model.block(talk).is_some());

    // With a spot of its own it can't be taken to another session.
    host.ok(Op::Place {
        block: talk,
        at: new_tab(elsewhere),
    });
    let back = host.block(new_tab(session));
    assert_eq!(
        host.try_as(&outside, rebind(back)).unwrap_err(),
        Refusal::Bound {
            block: talk,
            to: back
        }
    );
    let near = host.block(new_tab(elsewhere));
    host.try_as(&outside, rebind(near)).unwrap();
}

#[test]
fn facts_that_contradict_a_block_are_refused_and_the_old_ones_stand() {
    let mut host = Host::new();
    let session = host.work();
    let placed = host.block(new_tab(session));
    let child = NewBlock {
        bound_to: Some(placed),
        ..new_block(LOCAL)
    };
    host.open(child, detached(session));
    let old = host.model.block(placed).unwrap().facts.known;
    for facts in [
        Facts {
            placeable: false,
            ..old
        },
        Facts {
            can_be_bound_to: false,
            ..old
        },
        Facts {
            needs_binding: true,
            ..old
        },
    ] {
        let set = Op::SetFacts {
            block: placed,
            facts,
        };
        let refused = host.try_as(&Caller::server(), set).unwrap_err();
        assert!(matches!(refused, Refusal::Breaks(_)), "{refused}");
        assert_eq!(host.model.block(placed).unwrap().facts.known, old);
    }
    let facts = Facts {
        can_run_again: false,
        ..old
    };
    assert_eq!(
        host.refused(Op::SetFacts {
            block: placed,
            facts
        }),
        Refusal::NotTheOwner
    );
    host.report(Op::SetFacts {
        block: placed,
        facts,
    });
    // Off screen, having nothing to show is fine.
    host.ok(Op::Place {
        block: placed,
        at: detached(session),
    });
    host.report(Op::SetFacts {
        block: placed,
        facts: Facts {
            placeable: false,
            ..facts
        },
    });
}
