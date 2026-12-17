//! Process crash boundaries: an abort right after a commit leaves one
//! complete operation; an abort before submitting leaves nothing.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "test assertions"
)]

mod support;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use phux_coordinator::{
    AuthorityGuard, Command, Coordinator, MAX_CERTIFICATE_SECS, ManualClock, ObjectiveId,
    OperationId, OperationOutcome, OperationState, Principal,
};
use support::{FileWitness, START, all_events, create_objective, current_test_name, spawn_self};

const OBJECTIVE_HEX: &str = "11111111111111111111111111111111";
const OPERATION_HEX: &str = "22222222222222222222222222222222";
const PRINCIPAL_HEX: &str = "3333333333333333333333333333333333333333333333333333333333333333";

fn objective_id() -> ObjectiveId {
    ObjectiveId::parse(OBJECTIVE_HEX).expect("objective")
}

fn operation_id() -> OperationId {
    OperationId::parse(OPERATION_HEX).expect("operation")
}

fn actor() -> Principal {
    Principal::parse(PRINCIPAL_HEX).expect("principal")
}

fn run_child(mode: &str, path: &Path, witness_path: &Path) {
    let child = spawn_self(
        &current_test_name(),
        &[
            ("PHUX_COORDINATOR_CRASH_CHILD", mode),
            ("PHUX_COORDINATOR_CRASH_PATH", &path.display().to_string()),
            (
                "PHUX_COORDINATOR_CRASH_WITNESS",
                &witness_path.display().to_string(),
            ),
        ],
    );
    let output = child.wait_with_output().expect("wait child");
    assert!(
        !output.status.success(),
        "child was expected to abort, not exit cleanly"
    );
}

fn child_entrypoint() -> Option<()> {
    let mode = std::env::var("PHUX_COORDINATOR_CRASH_CHILD").ok()?;
    let path = PathBuf::from(std::env::var("PHUX_COORDINATOR_CRASH_PATH").expect("path"));
    let witness_path =
        PathBuf::from(std::env::var("PHUX_COORDINATOR_CRASH_WITNESS").expect("witness path"));
    let clock = Arc::new(ManualClock::new(START));
    let witness = FileWitness::open(&witness_path);
    let mut coordinator = Coordinator::open_with_clock(&path, clock).expect("child open");
    let guard = coordinator.activate(&witness).expect("child activate");
    if mode == "after_submit" {
        let result = coordinator
            .submit(
                &guard,
                phux_coordinator::CommandEnvelope {
                    operation_id: operation_id(),
                    principal: actor(),
                    command: create_objective(objective_id()),
                    preconditions: Vec::new(),
                },
            )
            .expect("child submit");
        assert_eq!(result.state, OperationState::Succeeded);
    }
    std::process::abort();
}

#[test]
fn a_child_that_commits_then_aborts_leaves_one_complete_operation() {
    if child_entrypoint().is_some() {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("coordinator-v1.sqlite");
    let witness_path = dir.path().join("witness.json");
    run_child("after_submit", &path, &witness_path);

    let clock = Arc::new(ManualClock::new(START + MAX_CERTIFICATE_SECS));
    let witness = FileWitness::open(&witness_path);
    let mut reopened = Coordinator::open_with_clock(&path, clock).expect("reopen");
    assert_eq!(reopened.project().objectives().len(), 1);
    assert_eq!(reopened.project().runs().len(), 0);
    let guard: AuthorityGuard = reopened.activate(&witness).expect("activate after crash");
    let events = all_events(&reopened, &guard);
    assert_eq!(events.len(), 1, "exactly one committed event");
    let stored = reopened
        .lookup_operation(&guard, operation_id())
        .expect("lookup")
        .expect("admitted operation is durable");
    assert_eq!(stored.state, OperationState::Succeeded);
    assert!(matches!(stored.outcome, OperationOutcome::Succeeded { .. }));
    assert_eq!(
        reopened
            .project()
            .objectives()
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        vec![objective_id()]
    );

    // Replaying the request after the crash returns the stored result and
    // appends nothing: no second object or event appears.
    let replayed = reopened
        .submit(
            &guard,
            phux_coordinator::CommandEnvelope {
                operation_id: operation_id(),
                principal: actor(),
                command: create_objective(objective_id()),
                preconditions: Vec::new(),
            },
        )
        .expect("replay");
    assert_eq!(replayed.outcome, stored.outcome);
    assert_eq!(all_events(&reopened, &guard), events);
    assert_eq!(reopened.project().objectives().len(), 1);
}

#[test]
fn a_child_that_aborts_before_submitting_leaves_an_empty_activated_store() {
    if child_entrypoint().is_some() {
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("coordinator-v1.sqlite");
    let witness_path = dir.path().join("witness.json");
    run_child("before_submit", &path, &witness_path);

    let clock = Arc::new(ManualClock::new(START + MAX_CERTIFICATE_SECS));
    let witness = FileWitness::open(&witness_path);
    let mut reopened = Coordinator::open_with_clock(&path, clock).expect("reopen");
    assert!(reopened.project().objectives().is_empty());
    let guard = reopened.activate(&witness).expect("activate after crash");
    assert!(
        all_events(&reopened, &guard).is_empty(),
        "no event was committed before the abort"
    );
    assert_eq!(
        reopened
            .lookup_operation(&guard, operation_id())
            .expect("lookup"),
        None
    );
    let result = reopened
        .submit(
            &guard,
            phux_coordinator::CommandEnvelope {
                operation_id: operation_id(),
                principal: actor(),
                command: Command::CreateObjective {
                    objective_id: objective_id(),
                    document_schema: 1,
                    document: "objective document".to_owned(),
                },
                preconditions: Vec::new(),
            },
        )
        .expect("submit after crash");
    assert_eq!(result.state, OperationState::Succeeded);
    assert_eq!(all_events(&reopened, &guard).len(), 1);
    assert_eq!(reopened.project().objectives().len(), 1);
}
