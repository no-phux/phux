//! Every event a server can send has its own stable `event` name.

use phux_protocol::ids::{ActivationId, ResourceKey, Revision, SessionKey};
use phux_protocol::wire::frame::{AgentEvent, ExecState, Outcome};

use crate::watch::{WatchEvent, event_json};

fn session() -> SessionKey {
    SessionKey::new([1; 16]).expect("non-zero")
}

fn resource() -> ResourceKey {
    ResourceKey::new([2; 16]).expect("non-zero")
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
