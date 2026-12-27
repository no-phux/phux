use super::*;
use crate::testkit::{ScriptSpec, connect_one};
use phux_protocol::ids::ResourceKind;

fn session() -> ResourceId {
    ResourceId::local(9)
}

fn parent() -> ResourceId {
    ResourceId::local(7)
}

#[test]
fn emit_records_are_validated_before_any_byte_is_sent() {
    assert!(EmitRecord::new("prompt", serde_json::json!({ "chars": 4 })).is_ok());
    assert!(matches!(
        EmitRecord::new("frobnicate", serde_json::json!({})),
        Err(AgentSessionError::RecordInvalid(_))
    ));
    assert!(matches!(
        EmitRecord::new("stop", serde_json::json!("text")),
        Err(AgentSessionError::RecordInvalid(_))
    ));
    let huge = serde_json::json!({ "blob": "x".repeat(MAX_RECORD_BYTES) });
    assert!(matches!(
        EmitRecord::new("provider_raw", huge),
        Err(AgentSessionError::RecordInvalid(_))
    ));
    let line = EmitRecord::new("stop", serde_json::json!({}))
        .unwrap()
        .encode_line();
    let object: serde_json::Value = serde_json::from_slice(&line[..line.len() - 1]).unwrap();
    assert_eq!(object, serde_json::json!({ "type": "stop", "data": {} }));
    assert_eq!(line.last(), Some(&b'\n'));
}

mod follow_gaps;
