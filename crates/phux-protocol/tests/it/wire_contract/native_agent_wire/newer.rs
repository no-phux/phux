//! Newer native requests shared by the decoder and live-server tests.

use phux_protocol::ids::ResourceId;
use phux_protocol::native_agent::{NativeRequest, NativeUpdate, SpawnNativeAgent};

/// Native requests a newer client extended: a field on the spawn spec, on
/// the request itself, and on a publication's update.
pub(super) fn requests() -> Vec<Vec<u8>> {
    let spawn = NativeRequest::Spawn {
        spec: SpawnNativeAgent {
            session: "s".into(),
            backend: "b".into(),
            provider: "p".into(),
            command: vec!["agent".into()],
            cwd: None,
            env: std::collections::BTreeMap::new(),
            native_id: None,
            guardian: None,
            guardian_key: None,
            guardian_expected: None,
        },
    };
    let close = NativeRequest::Close {
        agent_session_id: ResourceId::local(1),
        activation: "a".into(),
        binding_proof: "p".into(),
        generation: 1,
    };
    let publish = NativeRequest::Publish {
        agent_session_id: ResourceId::local(1),
        activation: "a".into(),
        binding_proof: "p".into(),
        generation: 1,
        publication_id: 1,
        update: NativeUpdate::Notice {
            level: "info".into(),
            text: "t".into(),
        },
    };
    let mut cases = Vec::new();
    for (request, path) in [(spawn, "spec"), (close, ""), (publish, "update")] {
        let mut json = serde_json::to_value(request).unwrap();
        let target = if path.is_empty() {
            &mut json
        } else {
            &mut json[path]
        };
        target["new_opt"] = serde_json::Value::Bool(true);
        cases.push(serde_json::to_vec(&json).unwrap());
    }
    cases
}
