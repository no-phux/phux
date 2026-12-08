//! JSON payloads for the organization, delivery and forward events.
//!
//! Keys print in their full base32 text form, as `phux ls --json` prints
//! them, so a consumer can join a `session_renamed` line to a session.
//! Revisions and epochs print as numbers.

use phux_client_runtime::activation::{core_exec_state, core_lifetime};
use phux_protocol::ids::Revision;
use phux_protocol::wire::frame::{
    ActorRef, AgentEvent, ArrangementOwner, ExecState, Outcome, SessionLifetime,
};
use serde_json::{Value, json};

use crate::selector::format_terminal_id;

/// The payload of a session-scoped event, or `None` for any other event.
pub(super) fn session_payload(event: &AgentEvent) -> Option<Value> {
    Some(match event {
        AgentEvent::SessionCreated {
            session,
            name,
            lifetime,
            revision,
        } => json!({
            "session": session.to_string(),
            "name": name,
            "lifetime": lifetime_name(*lifetime),
            "revision": revision.get(),
        }),
        AgentEvent::SessionRenamed {
            session,
            name,
            revision,
        }
        | AgentEvent::SessionDeleted {
            session,
            name,
            revision,
        } => json!({
            "session": session.to_string(),
            "name": name,
            "revision": revision.get(),
        }),
        AgentEvent::SessionProjectSet {
            session,
            project,
            revision,
        } => json!({
            "session": session.to_string(),
            "project": project,
            "revision": revision.get(),
        }),
        AgentEvent::SessionLifetimeChanged {
            session,
            lifetime,
            revision,
        } => json!({
            "session": session.to_string(),
            "lifetime": lifetime_name(*lifetime),
            "revision": revision.get(),
        }),
        AgentEvent::IntakeChanged {
            session,
            awaiting_organization,
            revision,
        } => json!({
            "session": session.to_string(),
            "awaiting_organization": awaiting_organization,
            "revision": revision.get(),
        }),
        _ => return None,
    })
}

/// The payload of a resource-record event, or `None` for any other event.
pub(super) fn resource_payload(event: &AgentEvent) -> Option<Value> {
    Some(match event {
        AgentEvent::MembershipChanged {
            resource,
            from,
            to,
            from_revision,
            to_revision,
        } => json!({
            "resource": resource.to_string(),
            "from": from.to_string(),
            "to": to.to_string(),
            "from_revision": from_revision.get(),
            "to_revision": to_revision.get(),
        }),
        AgentEvent::ResourceCreated {
            resource,
            session,
            kind,
        }
        | AgentEvent::ResourceRemoved {
            resource,
            session,
            kind,
        } => json!({
            "resource": resource.to_string(),
            "session": session.to_string(),
            "kind": kind.as_str(),
        }),
        AgentEvent::ActivationChanged {
            resource,
            activation,
            state,
            outcome,
        } => json!({
            "resource": resource.to_string(),
            "activation": activation.get(),
            "state": exec_state_name(*state),
            "outcome": outcome.map(outcome_json),
        }),
        AgentEvent::ArrangementChanged {
            arrangement,
            owner,
            revision,
        } => arrangement_json(&arrangement.to_string(), owner, revision.map(Revision::get)),
        AgentEvent::ResourceRenamed {
            resource,
            name,
            revision,
        } => json!({
            "resource": resource.to_string(),
            "name": name,
            "revision": revision.get(),
        }),
        AgentEvent::LeaseChanged {
            resource,
            epoch,
            holder,
        } => json!({
            "resource": resource.to_string(),
            "epoch": epoch.get(),
            "holder": holder.as_ref().map(actor_json),
        }),
        _ => return None,
    })
}

/// The payload of a delivery event: input, native results, link and
/// agent requests, and forwards. `None` for any other event.
pub(super) fn delivery_payload(event: &AgentEvent) -> Option<Value> {
    Some(match event {
        AgentEvent::InputActivity { origin } => json!({ "origin": origin }),
        AgentEvent::NativeAgentResult {
            agent_session_id,
            operation_id,
            disposition,
            detail,
        } => json!({
            "agent_session": format_terminal_id(agent_session_id),
            "operation_id": operation_id,
            "disposition": serde_json::to_value(disposition).unwrap_or(Value::Null),
            "detail": detail,
        }),
        // The intent itself is for the producer; a watcher learns only
        // that one arrived.
        AgentEvent::DocumentInput { .. } => json!({}),
        // The request bytes are key material; only the id is printed.
        AgentEvent::SshAgentRequest { id, .. } => json!({ "id": id }),
        AgentEvent::OpenUrl { id, url } => json!({ "id": id, "url": url }),
        AgentEvent::ForwardAccepted { listener, forward } => {
            json!({ "listener": listener, "forward": forward })
        }
        AgentEvent::ForwardStopped { listener } => json!({ "listener": listener }),
        _ => return None,
    })
}

/// The JSON shape of an actor, the same as the journal stamp's `actor`.
pub(super) fn actor_json(actor: &ActorRef) -> Value {
    json!({
        "client": actor.client.get(),
        "credential_id": actor.credential_id,
        "client_name": actor.client_name,
    })
}

fn arrangement_json(arrangement: &str, owner: &ArrangementOwner, revision: Option<u64>) -> Value {
    let (owner_kind, owner_key) = match owner {
        ArrangementOwner::Session(key) => ("session", key.to_string()),
        ArrangementOwner::Workspace(key) => ("workspace", key.to_string()),
        _ => ("unknown", String::new()),
    };
    json!({
        "arrangement": arrangement,
        "owner_kind": owner_kind,
        "owner": owner_key,
        "revision": revision,
    })
}

fn lifetime_name(lifetime: SessionLifetime) -> &'static str {
    core_lifetime(lifetime).map_or("unknown", |lifetime| lifetime.as_str())
}

fn exec_state_name(state: ExecState) -> &'static str {
    core_exec_state(state).map_or("unknown", |state| state.as_str())
}

fn outcome_json(outcome: Outcome) -> Value {
    match outcome {
        Outcome::Exited(code) => json!({ "exited": code }),
        Outcome::Signaled(signal) => json!({ "signaled": signal }),
        Outcome::Unobserved => json!("unobserved"),
        _ => json!("unknown"),
    }
}
