//! Activation, fencing, restart, and the single-writer lock.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "test assertions"
)]

mod support;

use phux_coordinator::{
    ActivationRefusal, AuthorityEpoch, Coordinator, Error, EventCut, MAX_CERTIFICATE_SECS,
    ObjectiveId, OperationId, StaleReason,
};
use support::{
    START, Setup, all_events, create_objective, create_run, current_test_name, principal,
    spawn_self, submit, submit_op,
};

#[test]
fn restart_preserves_lineage_ids_events_and_results_and_advances_authority() {
    let setup = Setup::new();
    let mut coordinator = setup.open();
    let guard = setup.activate(&mut coordinator);
    let lineage = coordinator.coordinator_id();
    let incarnation = coordinator.incarnation_id().expect("incarnation");
    let principal = principal();
    let objective_id = ObjectiveId::generate().expect("objective");
    let operation_id = OperationId::generate().expect("operation");
    let command = create_objective(objective_id);
    let applied = submit_op(
        &mut coordinator,
        &guard,
        principal,
        operation_id,
        command.clone(),
        Vec::new(),
    )
    .expect("submit");
    let events_before = all_events(&coordinator, &guard);
    assert_eq!(events_before.len(), 1);
    drop(coordinator);

    // A restart cannot re-activate while the crashed process's lease is
    // live; once the witness lease expires (60 s at most) it can.
    let mut reopened = setup.open();
    assert_eq!(reopened.coordinator_id(), lineage);
    assert!(reopened.active_guard().is_none());
    assert_eq!(
        reopened.project(),
        &phux_coordinator::Projection::replay(&events_before).expect("replay")
    );
    assert!(matches!(
        reopened.lookup_operation(&guard, operation_id),
        Err(Error::NotActivated)
    ));
    setup.clock.set(START + MAX_CERTIFICATE_SECS - 1);
    assert!(matches!(
        reopened.activate(&setup.witness),
        Err(Error::ActivationRefused(ActivationRefusal::LeaseActive))
    ));
    setup.clock.set(START + MAX_CERTIFICATE_SECS);

    let second = setup.activate(&mut reopened);
    let second_incarnation = reopened.incarnation_id().expect("incarnation");
    assert_ne!(
        second_incarnation, incarnation,
        "incarnation changes on restart"
    );
    assert_eq!(second.coordinator_id, lineage);
    assert_eq!(
        second.authority_epoch.get(),
        guard.authority_epoch.get() + 1
    );
    assert_eq!(
        second.activation_sequence.get(),
        guard.activation_sequence.get() + 1
    );
    assert_ne!(second.fencing_token_sha256, guard.fencing_token_sha256);

    // The old guard is fenced out.
    assert!(matches!(
        reopened.lookup_operation(&guard, operation_id),
        Err(Error::StaleAuthority(StaleReason::Mismatched))
    ));
    // The new guard reads the stored result under the same operation id.
    let stored = reopened
        .lookup_operation(&second, operation_id)
        .expect("lookup")
        .expect("present");
    assert_eq!(stored.state, applied.state);
    assert_eq!(stored.outcome, applied.outcome);
    assert_eq!(
        all_events(&reopened, &second).len(),
        events_before.len(),
        "lookup appends nothing"
    );
    // Replaying the identical command under the new epoch is also a no-op.
    let replay = submit_op(
        &mut reopened,
        &second,
        principal,
        operation_id,
        command,
        Vec::new(),
    )
    .expect("replay");
    assert_eq!(replay.outcome, applied.outcome);
    assert_eq!(all_events(&reopened, &second).len(), events_before.len());
    assert_eq!(reopened.project().objectives().len(), 1);
    assert_eq!(reopened.project().event_cut(), stored.completed_sequence);
}

#[test]
fn stale_mismatched_and_unknown_guards_fail_before_mutation_or_lookup() {
    let setup = Setup::new();
    let mut coordinator = setup.open();
    assert!(matches!(
        coordinator.events_after(
            &phux_coordinator::AuthorityGuard {
                coordinator_id: coordinator.coordinator_id(),
                authority_epoch: AuthorityEpoch::new(1).expect("epoch"),
                activation_sequence: phux_coordinator::ActivationSequence::new(1).expect("seq"),
                fencing_token_sha256: [7; 32],
            },
            EventCut::ZERO,
            1
        ),
        Err(Error::NotActivated)
    ));
    let guard = setup.activate(&mut coordinator);
    let principal = principal();
    let objective_id = ObjectiveId::generate().expect("objective");
    submit(
        &mut coordinator,
        &guard,
        principal,
        create_objective(objective_id),
    );
    let baseline = all_events(&coordinator, &guard).len();

    let mut wrong_epoch = guard;
    wrong_epoch.authority_epoch =
        AuthorityEpoch::new(guard.authority_epoch.get() + 1).expect("epoch");
    let mut wrong_activation = guard;
    wrong_activation.activation_sequence =
        phux_coordinator::ActivationSequence::new(guard.activation_sequence.get() + 1)
            .expect("seq");
    let mut wrong_token = guard;
    wrong_token.fencing_token_sha256 = [0xAB; 32];
    let mut wrong_coordinator = guard;
    wrong_coordinator.coordinator_id = phux_coordinator::CoordinatorId::generate().expect("id");

    for stale in [
        wrong_epoch,
        wrong_activation,
        wrong_token,
        wrong_coordinator,
    ] {
        let attempted = OperationId::generate().expect("operation");
        let refused = submit_op(
            &mut coordinator,
            &stale,
            principal,
            attempted,
            create_run(
                objective_id,
                phux_coordinator::RunId::generate().expect("run"),
            ),
            Vec::new(),
        );
        assert!(
            matches!(refused, Err(Error::StaleAuthority(StaleReason::Mismatched))),
            "{refused:?}"
        );
        assert!(matches!(
            coordinator.lookup_operation(&stale, attempted),
            Err(Error::StaleAuthority(StaleReason::Mismatched))
        ));
        assert!(matches!(
            coordinator.events_after(&stale, EventCut::ZERO, 10),
            Err(Error::StaleAuthority(StaleReason::Mismatched))
        ));
        // Nothing was admitted for the refused attempt.
        assert_eq!(
            coordinator
                .lookup_operation(&guard, attempted)
                .expect("lookup"),
            None
        );
    }
    assert_eq!(all_events(&coordinator, &guard).len(), baseline);
    assert_eq!(coordinator.project().runs().len(), 0);
}

#[test]
fn an_expired_activation_is_refused_before_mutation_and_lookup() {
    let setup = Setup::new();
    let mut coordinator = setup.open();
    let guard = setup.activate(&mut coordinator);
    let principal = principal();
    let objective_id = ObjectiveId::generate().expect("objective");
    let operation_id = OperationId::generate().expect("operation");
    let applied = submit_op(
        &mut coordinator,
        &guard,
        principal,
        operation_id,
        create_objective(objective_id),
        Vec::new(),
    )
    .expect("submit");
    assert_eq!(guard.authority_epoch.get(), 1);

    setup.clock.set(START + MAX_CERTIFICATE_SECS);
    let attempted = OperationId::generate().expect("operation");
    let refused = submit_op(
        &mut coordinator,
        &guard,
        principal,
        attempted,
        create_objective(ObjectiveId::generate().expect("objective")),
        Vec::new(),
    );
    assert!(matches!(
        refused,
        Err(Error::StaleAuthority(StaleReason::Expired))
    ));
    assert!(matches!(
        coordinator.lookup_operation(&guard, operation_id),
        Err(Error::StaleAuthority(StaleReason::Expired))
    ));
    assert!(matches!(
        coordinator.events_after(&guard, EventCut::ZERO, 10),
        Err(Error::StaleAuthority(StaleReason::Expired))
    ));
    assert_eq!(coordinator.project().objectives().len(), 1);
    assert!(
        coordinator
            .lookup_operation(&guard, applied.operation_id)
            .is_err()
    );

    // The witness lease has expired with the clock, so a fresh activation
    // advances the epoch and works again.
    setup.clock.set(START + MAX_CERTIFICATE_SECS + 1);
    let renewed = setup.activate(&mut coordinator);
    assert_eq!(renewed.authority_epoch.get(), 2);
    assert_eq!(renewed.activation_sequence.get(), 2);
    let admitted = submit_op(
        &mut coordinator,
        &renewed,
        principal,
        attempted,
        create_objective(ObjectiveId::generate().expect("objective")),
        Vec::new(),
    );
    assert!(admitted.is_ok(), "{admitted:?}");
    assert_eq!(coordinator.project().objectives().len(), 2);
}

#[test]
fn a_handle_cannot_activate_twice() {
    let setup = Setup::new();
    let mut coordinator = setup.open();
    setup.activate(&mut coordinator);
    let again = coordinator.activate(&setup.witness);
    assert!(
        matches!(
            again,
            Err(Error::Conflict {
                object: "authority",
                ..
            })
        ),
        "{again:?}"
    );
}

#[test]
fn a_copied_store_cannot_activate_while_the_prior_lease_is_active() {
    let setup = Setup::new();
    let mut original = setup.open();
    let guard = setup.activate(&mut original);
    let lineage = original.coordinator_id();
    let principal = principal();
    let objective_id = ObjectiveId::generate().expect("objective");
    submit(
        &mut original,
        &guard,
        principal,
        create_objective(objective_id),
    );
    // Closing the last connection checkpoints the durable file; the witness
    // keeps the prior lease active.
    drop(original);
    let copy_path = setup.path.with_file_name("copied-v1.sqlite");
    std::fs::copy(&setup.path, &copy_path).expect("copy store");

    let mut copy = setup.open_at(&copy_path);
    assert_eq!(copy.coordinator_id(), lineage);
    assert_eq!(copy.project().objectives().len(), 1);
    let refused = copy.activate(&setup.witness);
    assert!(
        matches!(
            refused,
            Err(Error::ActivationRefused(ActivationRefusal::LeaseActive))
        ),
        "{refused:?}"
    );
    assert!(copy.active_guard().is_none());

    // The original store cannot rebind either while the copied activation or
    // its own prior lease is live.
    let mut reopened = setup.open();
    assert!(matches!(
        reopened.activate(&setup.witness),
        Err(Error::ActivationRefused(ActivationRefusal::LeaseActive))
    ));

    // Expiry releases the witness lease; only then may the copy activate, and
    // its epoch advances past both the store's and the witness's.
    setup.clock.advance(MAX_CERTIFICATE_SECS);
    let copy_guard = copy
        .activate(&setup.witness)
        .expect("activate after expiry");
    assert_eq!(copy_guard.authority_epoch.get(), 2);
    assert_eq!(copy_guard.activation_sequence.get(), 2);
    let copy_events = all_events(&copy, &copy_guard);
    assert_eq!(copy_events.len(), 1, "the copy carries the committed event");
    // Successor activation from the original is fenced by the copy's lease.
    assert!(matches!(
        reopened.activate(&setup.witness),
        Err(Error::ActivationRefused(ActivationRefusal::LeaseActive))
    ));
}

#[test]
fn one_writer_holds_the_lock_and_others_refuse_cleanly() {
    if std::env::var_os("PHUX_COORDINATOR_CHILD_BUSY").is_some() {
        let path = std::env::var("PHUX_COORDINATOR_PATH").expect("path");
        let result = Coordinator::try_open(std::path::Path::new(&path));
        match result {
            Err(Error::Busy) => return,
            other => panic!("expected busy, got {other:?}"),
        }
    }
    let setup = Setup::new();
    let mut coordinator = setup.open();
    let guard = setup.activate(&mut coordinator);
    let principal = principal();
    submit(
        &mut coordinator,
        &guard,
        principal,
        create_objective(ObjectiveId::generate().expect("objective")),
    );
    // Same process, second handle.
    assert!(matches!(
        Coordinator::try_open(&setup.path),
        Err(Error::Busy)
    ));

    let name = current_test_name();
    let child = spawn_self(
        &name,
        &[
            ("PHUX_COORDINATOR_CHILD_BUSY", "1"),
            ("PHUX_COORDINATOR_PATH", &setup.path.display().to_string()),
        ],
    );
    let output = child.wait_with_output().expect("wait");
    assert!(
        output.status.success(),
        "child failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(coordinator.project().objectives().len(), 1);
    // The lock still belongs to this writer until drop.
    assert!(matches!(
        Coordinator::try_open_with_clock(&setup.path, setup.clock.clone()),
        Err(Error::Busy)
    ));
    drop(coordinator);
    assert!(Coordinator::try_open(&setup.path).is_ok());
}
