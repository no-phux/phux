//! Every event a server can send has its own stable `event` name.

use std::collections::HashSet;

use phux_protocol::ids::{
    ActivationId, ArrangementKey, ClientId, LeaseEpoch, ResourceId, ResourceKey, ResourceKind,
    Revision, SessionKey,
};
use phux_protocol::native_agent::NativeDisposition;
use phux_protocol::wire::frame::{
    ActorRef, AgentEvent, ArrangementOwner, ExecState, Outcome, SessionLifetime,
};

use crate::watch::{EVENT_NAMES, WatchEvent, event_json, event_name};

fn session() -> SessionKey {
    SessionKey::new([1; 16]).expect("non-zero")
}

fn resource() -> ResourceKey {
    ResourceKey::new([2; 16]).expect("non-zero")
}

/// One value of every organization, delivery and forward event.
fn org_events() -> Vec<AgentEvent> {
    vec![
        AgentEvent::InputActivity {
            origin: "cli".into(),
        },
        AgentEvent::SessionCreated {
            session: session(),
            name: "work".into(),
            lifetime: SessionLifetime::Persistent,
            revision: Revision::new(1),
        },
        AgentEvent::SessionRenamed {
            session: session(),
            name: "build".into(),
            revision: Revision::new(2),
        },
        AgentEvent::SessionProjectSet {
            session: session(),
            project: Some("phux".into()),
            revision: Revision::new(3),
        },
        AgentEvent::SessionDeleted {
            session: session(),
            name: "build".into(),
            revision: Revision::new(4),
        },
        AgentEvent::SessionLifetimeChanged {
            session: session(),
            lifetime: SessionLifetime::Ephemeral,
            revision: Revision::new(5),
        },
        AgentEvent::MembershipChanged {
            resource: resource(),
            from: session(),
            to: SessionKey::new([3; 16]).expect("non-zero"),
            from_revision: Revision::new(6),
            to_revision: Revision::new(1),
        },
        AgentEvent::ResourceCreated {
            resource: resource(),
            session: session(),
            kind: ResourceKind::Terminal,
        },
        AgentEvent::ResourceRemoved {
            resource: resource(),
            session: session(),
            kind: ResourceKind::Terminal,
        },
        AgentEvent::ActivationChanged {
            resource: resource(),
            activation: ActivationId::new(1),
            state: ExecState::Completed,
            outcome: Some(Outcome::Exited(0)),
        },
        AgentEvent::ArrangementChanged {
            arrangement: ArrangementKey::new([4; 16]).expect("non-zero"),
            owner: ArrangementOwner::Session(session()),
            revision: None,
        },
        AgentEvent::ResourceRenamed {
            resource: resource(),
            name: Some("editor".into()),
            revision: Revision::new(2),
        },
        AgentEvent::LeaseChanged {
            resource: resource(),
            epoch: LeaseEpoch::new(3),
            holder: Some(ActorRef::new(ClientId::new(9))),
        },
        AgentEvent::IntakeChanged {
            session: session(),
            awaiting_organization: true,
            revision: Revision::new(7),
        },
        AgentEvent::NativeAgentResult {
            agent_session_id: ResourceId::local(8),
            operation_id: 5,
            disposition: NativeDisposition::Completed,
            detail: None,
        },
        AgentEvent::DocumentInput {
            intent: phux_protocol::wire::frame::DocumentInput::Navigate {
                url: "https://example.com".into(),
            },
        },
        AgentEvent::SshAgentRequest {
            id: 1,
            message: vec![11],
        },
        AgentEvent::OpenUrl {
            id: 2,
            url: "https://example.com".into(),
        },
        AgentEvent::ForwardAccepted {
            listener: 1,
            forward: 2,
        },
        AgentEvent::ForwardStopped { listener: 1 },
    ]
}

#[test]
fn every_org_event_has_its_own_listed_name() {
    let mut seen = HashSet::new();
    for event in org_events() {
        let name = event_name(&event);
        assert_ne!(name, "unknown", "{event:?} has no name");
        assert!(EVENT_NAMES.contains(&name), "{name} is not in EVENT_NAMES");
        assert!(seen.insert(name), "{name} names two events");
    }
}

#[test]
fn event_names_are_sorted_and_unique() {
    let mut sorted = EVENT_NAMES.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted, EVENT_NAMES);
}

#[test]
fn org_events_carry_their_fields() {
    let line = |event| {
        event_json(&WatchEvent {
            terminal: None,
            event,
            stamp: None,
        })
    };
    let renamed = line(AgentEvent::SessionRenamed {
        session: session(),
        name: "build".into(),
        revision: Revision::new(2),
    });
    assert_eq!(renamed["event"], "session_renamed");
    assert_eq!(renamed["session"], session().to_string());
    assert_eq!(renamed["name"], "build");
    assert_eq!(renamed["revision"], 2);

    let stopped = line(AgentEvent::ForwardStopped { listener: 4 });
    assert_eq!(stopped["event"], "forward_stopped");
    assert_eq!(stopped["listener"], 4);

    let activation = line(AgentEvent::ActivationChanged {
        resource: resource(),
        activation: ActivationId::new(1),
        state: ExecState::Completed,
        outcome: Some(Outcome::Signaled(9)),
    });
    assert_eq!(activation["state"], "completed");
    assert_eq!(activation["outcome"]["signaled"], 9);

    // The agent request's bytes are never printed.
    let request = line(AgentEvent::SshAgentRequest {
        id: 1,
        message: vec![11],
    });
    assert!(request.get("message").is_none());
}
