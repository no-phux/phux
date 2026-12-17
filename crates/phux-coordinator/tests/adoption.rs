//! No heuristic terminal adoption: pre-existing terminal-looking facts never
//! become work sessions or bindings; only an explicit typed binding command
//! creates one.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "test assertions"
)]

mod support;

use phux_coordinator::{
    BindingId, BindingRef, BindingState, Command, Error, IncarnationId, ObjectiveId, RunId,
    WorkSessionId,
};
use rusqlite::Connection;
use support::{
    Setup, all_events, create_objective, create_run, create_session, end_binding, open_binding,
    principal, submit, submit_result,
};

#[test]
fn preexisting_terminal_like_rows_never_become_work_sessions_or_bindings() {
    let setup = Setup::new();
    let objective_id = ObjectiveId::generate().expect("objective");
    let run_id = RunId::generate().expect("run");
    {
        let mut coordinator = setup.open();
        let guard = setup.activate(&mut coordinator);
        let actor = principal();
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
        assert!(coordinator.project().bindings().is_empty());
        assert!(coordinator.project().work_sessions().is_empty());
    }

    // Pretend an older host left terminal facts behind in the same file.
    {
        let conn = Connection::open(&setup.path).expect("raw open");
        conn.execute_batch(
            "CREATE TABLE terminal_facts (
                 pid INTEGER, title TEXT, cwd TEXT, ordinal INTEGER, host TEXT, stream_id TEXT
             );
             INSERT INTO terminal_facts VALUES
                 (4242, 'build', '/home/user/project', 1, 'host-a', 'stream-1'),
                 (4243, 'tests', '/home/user/project', 2, 'host-a', 'stream-2');",
        )
        .expect("inject terminal facts");
    }

    setup
        .clock
        .set(support::START + phux_coordinator::MAX_CERTIFICATE_SECS);
    let mut reopened = setup.open();
    assert!(
        reopened.project().work_sessions().is_empty(),
        "terminal facts must not mint work sessions"
    );
    assert!(
        reopened.project().bindings().is_empty(),
        "terminal facts must not mint bindings"
    );
    assert_eq!(reopened.project().objectives().len(), 1);
    assert_eq!(reopened.project().runs().len(), 1);

    let guard = setup.activate(&mut reopened);
    let actor = principal();
    let session_id = WorkSessionId::generate().expect("session");
    submit(
        &mut reopened,
        &guard,
        actor,
        create_session(run_id, session_id),
    );
    assert!(
        reopened.project().bindings().is_empty(),
        "a session without an explicit binding command has no binding"
    );
    assert_eq!(all_events(&reopened, &guard).len(), 3);

    // Only the explicit typed binding command creates a binding, and the
    // stored record is exactly the typed reference.
    let binding_id = BindingId::generate().expect("binding");
    let reference = BindingRef {
        owner_authority_fingerprint: [0x42; 32],
        owner_incarnation: IncarnationId::generate().expect("incarnation"),
        resource_id: "l1/resource/terminal/exact".to_owned(),
    };
    submit(
        &mut reopened,
        &guard,
        actor,
        open_binding(session_id, binding_id, reference.clone()),
    );
    let bindings = reopened.project().bindings();
    assert_eq!(bindings.len(), 1);
    let stored = bindings.get(&binding_id).expect("binding");
    assert_eq!(stored.state, BindingState::Active);
    assert_eq!(stored.work_session_id, session_id);
    assert_eq!(stored.reference, reference);
    assert_eq!(stored.revision.get(), 1);
    assert_eq!(
        reopened
            .project()
            .work_session(session_id)
            .expect("session")
            .active_binding,
        Some(binding_id)
    );

    // Ending it is explicit too, and keeps the immutable record with a reason.
    submit(&mut reopened, &guard, actor, end_binding(binding_id));
    let ended = reopened
        .project()
        .bindings()
        .get(&binding_id)
        .expect("binding remains");
    assert_eq!(ended.state, BindingState::Ended);
    assert_eq!(
        ended.end_reason,
        Some(phux_coordinator::BindingEndReason::Completed)
    );
}

#[test]
fn malformed_binding_references_are_refused_before_admission() {
    let setup = Setup::new();
    let mut coordinator = setup.open();
    let guard = setup.activate(&mut coordinator);
    let actor = principal();
    let objective_id = ObjectiveId::generate().expect("objective");
    let run_id = RunId::generate().expect("run");
    let session_id = WorkSessionId::generate().expect("session");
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
    submit(
        &mut coordinator,
        &guard,
        actor,
        create_session(run_id, session_id),
    );

    let zero_fingerprint = BindingRef {
        owner_authority_fingerprint: [0; 32],
        owner_incarnation: IncarnationId::generate().expect("incarnation"),
        resource_id: "l1/resource/terminal/exact".to_owned(),
    };
    let refused = submit_result(
        &mut coordinator,
        &guard,
        actor,
        Command::OpenBinding {
            work_session_id: session_id,
            binding_id: BindingId::generate().expect("binding"),
            reference: zero_fingerprint,
        },
        Vec::new(),
    );
    assert!(
        matches!(refused, Err(Error::Malformed { .. })),
        "{refused:?}"
    );

    let empty_resource = BindingRef {
        owner_authority_fingerprint: [7; 32],
        owner_incarnation: IncarnationId::generate().expect("incarnation"),
        resource_id: String::new(),
    };
    let refused = submit_result(
        &mut coordinator,
        &guard,
        actor,
        open_binding(
            session_id,
            BindingId::generate().expect("binding"),
            empty_resource,
        ),
        Vec::new(),
    );
    assert!(
        matches!(refused, Err(Error::Malformed { .. })),
        "{refused:?}"
    );
    assert!(coordinator.project().bindings().is_empty());
    assert_eq!(all_events(&coordinator, &guard).len(), 3);
}

#[test]
fn a_signal_is_closed_and_bound_to_its_session_without_touching_bindings() {
    let setup = Setup::new();
    let mut coordinator = setup.open();
    let guard = setup.activate(&mut coordinator);
    let actor = principal();
    let objective_id = ObjectiveId::generate().expect("objective");
    let run_id = RunId::generate().expect("run");
    let session_id = WorkSessionId::generate().expect("session");
    let signal_id = phux_coordinator::SignalId::generate().expect("signal");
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
    submit(
        &mut coordinator,
        &guard,
        actor,
        create_session(run_id, session_id),
    );
    submit(
        &mut coordinator,
        &guard,
        actor,
        support::add_signal(session_id, signal_id),
    );
    let signal = coordinator
        .project()
        .signal(signal_id)
        .expect("signal record");
    assert_eq!(signal.work_session_id, session_id);
    assert!(coordinator.project().bindings().is_empty());

    // A signal on a missing session is refused with no side effects.
    let refused = submit_result(
        &mut coordinator,
        &guard,
        actor,
        support::add_signal(
            WorkSessionId::generate().expect("session"),
            phux_coordinator::SignalId::generate().expect("signal"),
        ),
        Vec::new(),
    );
    assert!(
        matches!(refused, Err(Error::NotFound { .. })),
        "{refused:?}"
    );
}
