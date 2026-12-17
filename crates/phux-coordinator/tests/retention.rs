//! Bounded retention: tombstone before delete, tombstones held while created
//! state exists, and no mutation from an invalid policy.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "test assertions"
)]

mod support;

use phux_coordinator::{
    Error, FinalState, ObjectiveId, OperationId, OperationOutcome, OperationState,
};
use support::{
    START, Setup, all_events, change_retention, create_objective, principal, retention, submit_op,
    submit_result,
};

#[test]
fn prune_tombstones_due_results_and_keeps_created_state_tombstones() {
    let setup = Setup::new();
    let mut coordinator = setup.open();
    let guard = setup.activate(&mut coordinator);
    let actor = principal();

    let objective_id = ObjectiveId::generate().expect("objective");
    let objective_op = OperationId::generate().expect("operation");
    let objective_result = submit_op(
        &mut coordinator,
        &guard,
        actor,
        objective_op,
        create_objective(objective_id),
        Vec::new(),
    )
    .expect("create objective");
    let objective_digest = objective_result.command_digest;

    let policy_op = OperationId::generate().expect("operation");
    let policy = retention(10);
    let policy_result = submit_op(
        &mut coordinator,
        &guard,
        actor,
        policy_op,
        change_retention(10),
        Vec::new(),
    )
    .expect("change retention");
    assert_eq!(policy_result.state, OperationState::Succeeded);
    let events_before = all_events(&coordinator, &guard);

    // Nothing is due at the admission time.
    let fresh = coordinator.prune(START, &policy).expect("fresh prune");
    assert_eq!(fresh.tombstoned, 0);
    assert_eq!(fresh.deleted, 0);

    // Past the floor: both results tombstone; the retention operation created
    // no object, so its tombstone is deleted, while the objective's tombstone
    // stays because the objective exists.
    let aged = coordinator.prune(START + 100, &policy).expect("aged prune");
    assert_eq!(aged.tombstoned, 2);
    assert_eq!(aged.deleted, 1);

    let objective_lookup = coordinator
        .lookup_operation(&guard, objective_op)
        .expect("lookup")
        .expect("tombstone remains");
    assert_eq!(objective_lookup.state, OperationState::Tombstoned);
    assert_eq!(objective_lookup.command_digest, objective_digest);
    assert_eq!(
        objective_lookup.outcome,
        OperationOutcome::Tombstoned {
            final_state: FinalState::Succeeded
        }
    );
    assert_eq!(
        coordinator
            .lookup_operation(&guard, policy_op)
            .expect("lookup"),
        None,
        "tombstone of an operation that created no object is deleted"
    );
    assert_eq!(
        all_events(&coordinator, &guard),
        events_before,
        "pruning results does not drop events in this slice"
    );

    // A second pass finds nothing more to do and keeps the held tombstone.
    let repeated = coordinator
        .prune(START + 200, &policy)
        .expect("repeated prune");
    assert_eq!(repeated.tombstoned, 0);
    assert_eq!(repeated.deleted, 0);
    assert!(
        coordinator
            .lookup_operation(&guard, objective_op)
            .expect("lookup")
            .is_some()
    );
}

#[test]
fn tombstone_holds_while_its_created_object_remains() {
    let setup = Setup::new();
    let mut coordinator = setup.open();
    let guard = setup.activate(&mut coordinator);
    let actor = principal();
    let objective_id = ObjectiveId::generate().expect("objective");
    let objective_op = OperationId::generate().expect("operation");
    submit_op(
        &mut coordinator,
        &guard,
        actor,
        objective_op,
        create_objective(objective_id),
        Vec::new(),
    )
    .expect("submit");
    assert_eq!(
        coordinator
            .lookup_operation(&guard, objective_op)
            .expect("lookup")
            .expect("present")
            .state,
        OperationState::Succeeded
    );
    let aged = coordinator
        .prune(START + 100, &retention(10))
        .expect("prune");
    assert_eq!(aged.tombstoned, 1);
    assert_eq!(aged.deleted, 0, "created objective still exists");
    let lookup = coordinator
        .lookup_operation(&guard, objective_op)
        .expect("lookup")
        .expect("present");
    assert_eq!(lookup.state, OperationState::Tombstoned);
    assert!(matches!(
        lookup.outcome,
        OperationOutcome::Tombstoned {
            final_state: FinalState::Succeeded
        }
    ));
}

#[test]
fn invalid_retention_policy_is_refused_without_pruning() {
    let setup = Setup::new();
    let mut coordinator = setup.open();
    let guard = setup.activate(&mut coordinator);
    let actor = principal();
    let objective_op = OperationId::generate().expect("operation");
    submit_op(
        &mut coordinator,
        &guard,
        actor,
        objective_op,
        create_objective(ObjectiveId::generate().expect("objective")),
        Vec::new(),
    )
    .expect("submit");

    let zero_seconds = phux_coordinator::RetentionPolicy {
        operation_result_secs: 0,
        event_bytes: 1024,
        artifact_bytes: 1024,
    };
    assert!(matches!(
        coordinator.prune(START + 100, &zero_seconds),
        Err(Error::Malformed { .. })
    ));
    assert!(matches!(
        submit_result(
            &mut coordinator,
            &guard,
            actor,
            phux_coordinator::Command::ChangeRetention {
                policy: zero_seconds
            },
            Vec::new(),
        ),
        Err(Error::Malformed { .. })
    ));
    let lookup = coordinator
        .lookup_operation(&guard, objective_op)
        .expect("lookup")
        .expect("present");
    assert_eq!(lookup.state, OperationState::Succeeded);
}
