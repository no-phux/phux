//! Durable operation identity, revision preconditions, event paging, and
//! pure-replay equivalence.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "test assertions"
)]

mod support;

use phux_coordinator::{
    Command, Error, EventCut, EventSequence, MAX_CERTIFICATE_SECS, MAX_EVENT_PAGE, ObjectRef,
    ObjectRevision, OperationId, OperationOutcome, OperationState, Precondition, Projection,
    StaleReason,
};
use support::{
    Setup, all_events, binding_ref, create_objective, create_run, create_session, end_binding,
    open_binding, principal, retention, submit, submit_op, submit_result,
};

#[test]
fn duplicate_operation_replays_stored_result_and_conflicts_on_changed_command_or_principal() {
    let setup = Setup::new();
    let mut coordinator = setup.open();
    let guard = setup.activate(&mut coordinator);
    let actor = principal();
    let objective_id = phux_coordinator::ObjectiveId::generate().expect("objective");
    let operation_id = OperationId::generate().expect("operation");
    let command = create_objective(objective_id);
    let first = submit_op(
        &mut coordinator,
        &guard,
        actor,
        operation_id,
        command.clone(),
        Vec::new(),
    )
    .expect("first admission");
    assert_eq!(first.state, OperationState::Succeeded);
    let events_after_first = all_events(&coordinator, &guard);
    assert_eq!(events_after_first.len(), 1);

    // Same principal and command digest: exact stored result, no new events.
    let replay = submit_op(
        &mut coordinator,
        &guard,
        actor,
        operation_id,
        command.clone(),
        Vec::new(),
    )
    .expect("replay");
    assert_eq!(replay, first);
    assert_eq!(all_events(&coordinator, &guard), events_after_first);
    assert_eq!(coordinator.project().objectives().len(), 1);

    // Same operation id with a different command: conflict, no mutation.
    let different = create_objective(phux_coordinator::ObjectiveId::generate().expect("objective"));
    let conflict = submit_op(
        &mut coordinator,
        &guard,
        actor,
        operation_id,
        different,
        Vec::new(),
    );
    assert!(
        matches!(conflict, Err(Error::OperationConflict { .. })),
        "{conflict:?}"
    );

    // Same operation id and command under a different principal: conflict.
    let other_actor = principal();
    let conflict = submit_op(
        &mut coordinator,
        &guard,
        other_actor,
        operation_id,
        command,
        Vec::new(),
    );
    assert!(
        matches!(conflict, Err(Error::OperationConflict { .. })),
        "{conflict:?}"
    );
    assert_eq!(all_events(&coordinator, &guard), events_after_first);
    assert_eq!(coordinator.project().objectives().len(), 1);

    // Lookup returns the stored result; an unseen id is `None`.
    assert_eq!(
        coordinator
            .lookup_operation(&guard, operation_id)
            .expect("lookup")
            .expect("present"),
        first
    );
    assert_eq!(
        coordinator
            .lookup_operation(&guard, OperationId::generate().expect("operation"))
            .expect("lookup"),
        None
    );
}

#[test]
fn live_projection_equals_pure_replay_after_every_command_and_after_reopen() {
    let setup = Setup::new();
    let mut coordinator = setup.open();
    let guard = setup.activate(&mut coordinator);
    let actor = principal();
    let objective_id = phux_coordinator::ObjectiveId::generate().expect("objective");
    let run_id = phux_coordinator::RunId::generate().expect("run");
    let session_id = phux_coordinator::WorkSessionId::generate().expect("session");
    let binding_id = phux_coordinator::BindingId::generate().expect("binding");
    let signal_id = phux_coordinator::SignalId::generate().expect("signal");

    let commands = [
        create_objective(objective_id),
        create_run(objective_id, run_id),
        create_session(run_id, session_id),
        open_binding(session_id, binding_id, binding_ref("equivalence")),
        phux_coordinator::Command::AddSignal {
            work_session_id: session_id,
            signal_id,
            kind: phux_coordinator::SignalKind::Policy,
            message: "check replay".to_owned(),
        },
        end_binding(binding_id),
        phux_coordinator::Command::ChangeRetention {
            policy: retention(30),
        },
    ];
    let mut previous_len = 0;
    for (index, command) in commands.into_iter().enumerate() {
        let result =
            submit_result(&mut coordinator, &guard, actor, command, Vec::new()).expect("submit");
        assert!(matches!(result.outcome, OperationOutcome::Succeeded { .. }));
        let events = all_events(&coordinator, &guard);
        assert!(
            events.len() > previous_len,
            "command {index} appended events"
        );
        previous_len = events.len();
        let replayed = Projection::replay(&events).expect("replay");
        assert_eq!(&replayed, coordinator.project());
        let last = events.last().expect("events exist");
        assert_eq!(replayed.event_cut(), EventCut::after(last.sequence));
    }

    let events_before = all_events(&coordinator, &guard);
    let projected_before = coordinator.project().clone();
    drop(coordinator);
    setup.clock.set(support::START + MAX_CERTIFICATE_SECS);
    let mut reopened = setup.open();
    assert_eq!(reopened.project(), &projected_before);
    let guard = setup.activate(&mut reopened);
    let events_after = all_events(&reopened, &guard);
    assert_eq!(events_after, events_before);
    assert_eq!(
        Projection::replay(&events_after).expect("replay"),
        projected_before
    );
}

#[test]
fn revision_preconditions_are_checked_before_admission() {
    let setup = Setup::new();
    let mut coordinator = setup.open();
    let guard = setup.activate(&mut coordinator);
    let actor = principal();
    let objective_id = phux_coordinator::ObjectiveId::generate().expect("objective");
    let run_id = phux_coordinator::RunId::generate().expect("run");
    submit(
        &mut coordinator,
        &guard,
        actor,
        create_objective(objective_id),
    );
    let stale_object = ObjectRef::from(objective_id);
    let stale = vec![Precondition {
        object: stale_object,
        expected_revision: ObjectRevision::new(2).expect("revision"),
    }];
    let rejected = submit_result(
        &mut coordinator,
        &guard,
        actor,
        create_run(objective_id, run_id),
        stale,
    );
    assert!(
        matches!(
            rejected,
            Err(Error::RevisionConflict {
                expected: 2,
                actual: 1,
                ..
            })
        ),
        "{rejected:?}"
    );
    assert!(coordinator.project().runs().is_empty());
    assert_eq!(all_events(&coordinator, &guard).len(), 1);

    let matching = vec![Precondition {
        object: stale_object,
        expected_revision: ObjectRevision::ONE,
    }];
    let accepted = submit_result(
        &mut coordinator,
        &guard,
        actor,
        create_run(objective_id, run_id),
        matching,
    )
    .expect("matching precondition");
    assert_eq!(accepted.state, OperationState::Succeeded);
    assert_eq!(coordinator.project().runs().len(), 1);
}

#[test]
fn invalid_commands_and_missing_parents_write_nothing() {
    let setup = Setup::new();
    let mut coordinator = setup.open();
    let guard = setup.activate(&mut coordinator);
    let actor = principal();
    let events_before = all_events(&coordinator, &guard);

    // Missing parent.
    let missing = submit_result(
        &mut coordinator,
        &guard,
        actor,
        create_run(
            phux_coordinator::ObjectiveId::generate().expect("objective"),
            phux_coordinator::RunId::generate().expect("run"),
        ),
        Vec::new(),
    );
    assert!(
        matches!(missing, Err(Error::NotFound { .. })),
        "{missing:?}"
    );

    // Malformed field is refused before admission and stays unlooked-up.
    let bad_op = OperationId::generate().expect("operation");
    let malformed = submit_op(
        &mut coordinator,
        &guard,
        actor,
        bad_op,
        Command::CreateObjective {
            objective_id: phux_coordinator::ObjectiveId::generate().expect("objective"),
            document_schema: 2,
            document: "bad schema".to_owned(),
        },
        Vec::new(),
    );
    assert!(
        matches!(malformed, Err(Error::Malformed { .. })),
        "{malformed:?}"
    );
    assert_eq!(
        coordinator
            .lookup_operation(&guard, bad_op)
            .expect("lookup"),
        None
    );

    // Duplicate object id is refused without adding a second event.
    let objective_id = phux_coordinator::ObjectiveId::generate().expect("objective");
    submit(
        &mut coordinator,
        &guard,
        actor,
        create_objective(objective_id),
    );
    let events_one = all_events(&coordinator, &guard);
    let duplicate = submit_result(
        &mut coordinator,
        &guard,
        actor,
        create_objective(objective_id),
        Vec::new(),
    );
    assert!(
        matches!(duplicate, Err(Error::ObjectExists { .. })),
        "{duplicate:?}"
    );
    assert_eq!(all_events(&coordinator, &guard), events_one);
    assert_eq!(coordinator.project().objectives().len(), 1);
    assert_ne!(events_before, events_one);
}

#[test]
fn event_reads_are_bounded_and_indexed_by_sequence() {
    let setup = Setup::new();
    let mut coordinator = setup.open();
    let guard = setup.activate(&mut coordinator);
    let actor = principal();
    let objective_id = phux_coordinator::ObjectiveId::generate().expect("objective");
    let run_id = phux_coordinator::RunId::generate().expect("run");
    submit(
        &mut coordinator,
        &guard,
        actor,
        create_objective(objective_id),
    );
    submit(
        &mut coordinator,
        &guard,
        actor,
        create_run(objective_id, run_id),
    );

    assert!(matches!(
        coordinator.events_after(&guard, EventCut::ZERO, 0),
        Err(Error::LimitExceeded { .. })
    ));
    assert!(matches!(
        coordinator.events_after(&guard, EventCut::ZERO, MAX_EVENT_PAGE + 1),
        Err(Error::LimitExceeded { .. })
    ));
    assert!(matches!(
        coordinator.events_after(
            &guard,
            EventCut::after(EventSequence::new(3).expect("sequence")),
            1
        ),
        Err(Error::InvalidCut { .. })
    ));

    let first = coordinator
        .events_after(&guard, EventCut::ZERO, 1)
        .expect("first page");
    assert_eq!(first.len(), 1);
    let cut = EventCut::after(first[0].sequence);
    let second = coordinator
        .events_after(&guard, cut, 1)
        .expect("second page");
    assert_eq!(second.len(), 1);
    assert!(second[0].sequence > first[0].sequence);
    let exhausted = coordinator
        .events_after(&guard, EventCut::after(second[0].sequence), 1)
        .expect("past end");
    assert!(exhausted.is_empty());
}

#[test]
fn replay_under_a_new_epoch_returns_the_same_result_and_appends_nothing() {
    let setup = Setup::new();
    let mut coordinator = setup.open();
    let guard = setup.activate(&mut coordinator);
    let actor = principal();
    let objective_id = phux_coordinator::ObjectiveId::generate().expect("objective");
    let operation_id = OperationId::generate().expect("operation");
    let command = create_objective(objective_id);
    let first = submit_op(
        &mut coordinator,
        &guard,
        actor,
        operation_id,
        command.clone(),
        Vec::new(),
    )
    .expect("submit");
    let events_before = all_events(&coordinator, &guard);
    drop(coordinator);

    setup.clock.advance(MAX_CERTIFICATE_SECS);
    let mut reopened = setup.open();
    let renewed = setup.activate(&mut reopened);
    assert!(matches!(
        reopened.lookup_operation(&guard, operation_id),
        Err(Error::StaleAuthority(StaleReason::Mismatched))
    ));
    let stored = reopened
        .lookup_operation(&renewed, operation_id)
        .expect("lookup")
        .expect("present");
    assert_eq!(stored.outcome, first.outcome);
    let replayed = submit_op(
        &mut reopened,
        &renewed,
        actor,
        operation_id,
        command,
        Vec::new(),
    )
    .expect("replay");
    assert_eq!(replayed.outcome, first.outcome);
    assert_eq!(all_events(&reopened, &renewed), events_before);
    assert_eq!(reopened.project().objectives().len(), 1);
}
