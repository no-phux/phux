//! What must still hold when something comes back long after it left, or its
//! server did.

use phux_core::ProcIdentity;
use phux_core::block::{
    Applied, BlockKey, Caller, CloseTarget, Command, CreatorGeneration, Effect, Evidence,
    FORGET_IDS_AFTER_MS, NewBlock, Op, Outcome, Reach, Refusal, RunId, RunState, StartNow,
    Withdrawn,
};

use crate::support::FAR;

use super::host::{
    Host, LOCAL, OUTSIDE, announced, close, creator, detached, new_block, new_tab, open, owner,
};

const PROC: ProcIdentity = ProcIdentity {
    pid: 7,
    pgid: 7,
    start_raw: 9,
    boot_id: [1; 16],
};

fn archive(host: &mut Host, block: BlockKey) {
    let why = Withdrawn::Archived;
    let withdraw = Op::Withdraw { block, why };
    host.try_as(&creator(OUTSIDE, 3), withdraw).unwrap();
}

/// Everything that may be forgotten is.
fn much_later(host: &mut Host) {
    host.now += 2 * FORGET_IDS_AFTER_MS;
    host.model
        .prune_receipts(phux_core::Stamp(host.now), 0, phux_core::Stamp(0));
    host.report(Op::ForgetIds { at_most: 9 });
}

/// Who a stop is sent to, and whether it kills.
fn stops(applied: &Applied) -> Vec<(u64, bool)> {
    let stops = applied.effects.iter().filter_map(|effect| match effect {
        Effect::Stop {
            generation, force, ..
        } => Some((generation.0, *force)),
        _ => None,
    });
    stops.collect()
}

#[test]
fn what_a_person_kept_private_stays_so_however_long_it_was_gone() {
    let mut host = Host::new();
    let session = host.work();
    let mail = host.announce(announced("mail"), detached(session));
    let reach = Reach::OwnerOnly;
    host.ok(Op::SetReach { block: mail, reach });
    archive(&mut host, mail);
    much_later(&mut host);
    let back = host.announce(announced("mail"), detached(session));
    assert_eq!(back, mail);
    assert_eq!(host.model.block(back).unwrap().reach, Reach::OwnerOnly);
}

#[test]
fn a_creator_does_not_overrule_what_a_person_chose_by_leaving() {
    let mut host = Host::new();
    let session = host.work();
    let mail = host.announce(announced("mail"), detached(session));
    let reach = Reach::Granted;
    host.ok(Op::SetReach { block: mail, reach });
    archive(&mut host, mail);
    let private = |start| NewBlock {
        reach: Reach::OwnerOnly,
        start,
        ..announced("mail")
    };
    host.announce(private(StartNow::AlreadyRunning), detached(session));
    assert_eq!(host.model.block(mail).unwrap().reach, Reach::Granted);
    // Someone who opens it may keep it to fewer.
    archive(&mut host, mail);
    host.open(private(StartNow::Yes), detached(session));
    assert_eq!(host.model.block(mail).unwrap().reach, Reach::OwnerOnly);
}

/// A host link repeats a request until it hears an answer.
#[test]
fn a_key_another_host_gave_never_starts_the_same_run_twice() {
    let mut host = Host::new();
    let session = host.work();
    let key = BlockKey::from_bytes([0xc1; 16]);
    let given = NewBlock {
        key: Some(key),
        external: Some("talk".parse().unwrap()),
        ..new_block(OUTSIDE)
    };
    let link = Caller {
        evidence: Evidence::Relayed { by: FAR },
        ..owner()
    };
    let command = Command {
        operation: host.operation(),
        op: open(given, new_tab(session)),
    };
    host.send(&link, &command).unwrap();
    assert_eq!(host.run(key), RunId::FIRST);
    host.ended(key, Outcome::Finished { ok: true });
    much_later(&mut host);
    host.send(&link, &command).unwrap();
    assert_eq!(host.run(key), RunId::FIRST.next());
}

/// Nobody resumes what the server itself runs, so finding it is the moment
/// to stop it.
#[test]
fn a_program_the_server_was_stopping_is_stopped_by_the_next_server() {
    for force in [false, true] {
        let mut host = Host::new();
        let session = host.work();
        let shell = host.open(new_block(LOCAL), new_tab(session));
        let run = host.run(shell);
        let started = |proc| Op::RunStarted {
            block: shell,
            run,
            generation: CreatorGeneration(3),
            proc,
        };
        host.report(started(Some(PROC)));
        let lost = Op::RunLost { block: shell, run };
        // One nobody wanted to stop goes on.
        assert_eq!(stops(&host.report(lost.clone())), []);
        host.report(Op::RunResumed {
            block: shell,
            run,
            generation: CreatorGeneration(3),
            proc: None,
        });
        host.ok(Op::StopRun {
            block: shell,
            run,
            force,
        });
        assert_eq!(stops(&host.report(lost)), [(3, force)]);
        let state = host.model.block(shell).unwrap().run.as_ref().unwrap().state;
        assert_eq!(state, RunState::Lost);
    }
}

#[test]
fn a_report_with_an_old_number_does_not_take_over_a_stop() {
    let mut host = Host::new();
    let session = host.work();
    let shell = host.block(new_tab(session));
    let run = host.run(shell);
    host.ok(close(CloseTarget::Block(shell), 0));
    assert_eq!(host.model.stops().count(), 1);
    // Whoever had it is gone too, or it would be refused for that.
    host.register(LOCAL, 9);
    let (block, generation, proc) = (shell, CreatorGeneration(0), None);
    for report in [
        Op::RunStarted {
            block,
            run,
            generation,
            proc,
        },
        Op::RunResumed {
            block,
            run,
            generation,
            proc,
        },
    ] {
        let refused = host.try_as(&Caller::server(), report);
        assert_eq!(refused.unwrap_err(), Refusal::NotTheOwner);
    }
}
