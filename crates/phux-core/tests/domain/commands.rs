//! [`phux_core::apply`]: each command's effect and each of its refusals.
//! The harness asserts that every refusal leaves the organization
//! unchanged and that every success preserves all invariants.

use phux_core::{
    ActivationId, Actor, ArrangementOwner, Attrs, Command, Effect, EntryRef, Event, ExecState,
    ExitOutcome, Group, LaunchMode, LayoutNode, NewResource, Op, Outcome, ProcIdentity, Refusal,
    Reply, ResourceKey, ResourceKind, Revision, SessionKey, SessionLifetime, SourcePin, SplitDir,
    TerminateMode, Verb,
};

use crate::support::{Harness, created, job, shell};

const A1: ActivationId = ActivationId::FIRST;

const fn ended(resource: ResourceKey, outcome: Outcome) -> Op {
    Op::ActivationEnded {
        resource,
        activation: A1,
        state: ExecState::Completed,
        diagnostic: None,
        outcome,
    }
}

const fn exited() -> Outcome {
    Outcome::Exit(ExitOutcome::exited(0))
}

fn create(name: &str, lifetime: SessionLifetime, resource: Option<NewResource>) -> Op {
    Op::SessionCreate {
        name: name.to_owned(),
        lifetime,
        attrs: Attrs::default(),
        resource,
    }
}

mod bound;
mod execution;
mod locks;
mod organization;
mod process;
mod sessions;

#[test]
fn authority_retains_legacy_serialized_designation_key() {
    let h = Harness::new();
    let authority = h.org.authority();
    let value = serde_json::to_value(authority).unwrap();
    assert!(value.get("inbox_session").is_some());
    assert!(value.get("intake_session").is_none());
    let restored: phux_core::Authority = serde_json::from_value(value).unwrap();
    assert_eq!(restored, *authority);
    assert_eq!(restored.intake_session(), h.inbox());
}

#[test]
fn a_store_with_a_resource_that_no_session_lists_is_refused() {
    let mut h = Harness::new();
    let s = h.create_session("work", SessionLifetime::Persistent);
    h.shell_in(s);
    let restore = |sessions: Vec<_>| {
        phux_core::Org::restore(
            *h.org.authority(),
            crate::support::INSTANCE,
            sessions,
            h.org.resources().cloned(),
            Vec::new(),
            Vec::new(),
        )
    };
    let mut sessions: Vec<_> = h.org.sessions().cloned().collect();
    for session in &mut sessions {
        session.arrangement = None;
    }
    restore(sessions.clone()).expect("consistent records restore");
    for session in &mut sessions {
        session.members.clear();
    }
    restore(sessions).unwrap_err();
}
