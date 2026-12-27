use phux_client::agent_session::EmitRecord;
use phux_client::attach::AttachError;
use phux_client::resource;
use phux_protocol::ids::ResourceId;

use super::*;

#[test]
fn data_defaults_to_an_empty_object_and_refuses_non_json() {
    assert_eq!(read_data(None).unwrap(), serde_json::json!({}));
    assert_eq!(
        read_data(Some(r#"{"chars":4}"#)).unwrap(),
        serde_json::json!({ "chars": 4 })
    );
    assert!(matches!(
        read_data(Some("not json")),
        Err(AgentSessionError::RecordInvalid(_))
    ));
    // A JSON value that is not an object is the record validator's
    // refusal, not the parser's.
    let parsed = read_data(Some("[1]")).unwrap();
    assert!(matches!(
        EmitRecord::new("stop", parsed),
        Err(AgentSessionError::RecordInvalid(_))
    ));
}

#[test]
fn every_library_error_lands_on_its_registered_code_and_exit() {
    let socket = Path::new("/tmp/unused.sock");
    let at = ResourceId::local(7);
    for (err, code, exit) in [
        (
            AgentSessionError::Unsupported,
            json_err::codes::UNSUPPORTED_SERVER,
            2,
        ),
        (
            AgentSessionError::NoSession {
                terminal: at.clone(),
            },
            json_err::codes::NO_AGENT_SESSION,
            2,
        ),
        (
            AgentSessionError::AmbiguousSession {
                terminal: at.clone(),
                candidates: vec![ResourceId::local(9), ResourceId::local(10)],
            },
            json_err::codes::AGENT_SESSION_AMBIGUOUS,
            2,
        ),
        (
            AgentSessionError::WrongKind {
                resource: at.clone(),
                expected: resource::AGENT_SESSION,
                actual: resource::TERMINAL.to_owned(),
            },
            json_err::codes::WRONG_RESOURCE_KIND,
            2,
        ),
        (
            AgentSessionError::ParentNotFound { parent: at.clone() },
            json_err::codes::PARENT_NOT_FOUND,
            1,
        ),
        (
            AgentSessionError::ParentKindMismatch { parent: at.clone() },
            json_err::codes::PARENT_KIND_MISMATCH,
            2,
        ),
        (
            AgentSessionError::RecordInvalid("x".to_owned()),
            json_err::codes::RECORD_INVALID,
            2,
        ),
        (
            AgentSessionError::NotProducer {
                resource: at,
                message: "x".to_owned(),
            },
            json_err::codes::NOT_PRODUCER,
            2,
        ),
        (
            AgentSessionError::Overflow("x".to_owned()),
            json_err::codes::OVERFLOW,
            2,
        ),
        (
            AgentSessionError::Refused("x".to_owned()),
            json_err::codes::AGENT_SESSION_REFUSED,
            1,
        ),
    ] {
        let status = report_session_error(false, &err, socket, "agent emit");
        assert_eq!(status, ExitCode::from(exit), "{code}: {err}");
    }
    // A transport failure keeps the shared no-server family (exit 1).
    let err = AgentSessionError::Transport(AttachError::Disconnected);
    assert_eq!(
        report_session_error(false, &err, socket, "agent log"),
        ExitCode::from(1)
    );
}
