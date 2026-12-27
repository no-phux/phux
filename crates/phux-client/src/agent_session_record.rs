//! `phux.agent-session/v1` provenance and the spawn-with-provenance wire work.
//!
//! The record is inert, terminal-scoped provenance (`plugin_id`,
//! `integration_id`, `native_id`) that `workspace save` archives and
//! `workspace restore` replays by re-resolving the integration's argv.
//!
//! Not `phux.agent/v1` ([`crate::agent_record`]) and not the `AgentSession`
//! resource kind ([`crate::agent_session`]).

use phux_protocol::wire::frame::{MAX_AGENT_SESSION_RECORD_BYTES, RESOURCE_AGENT_SESSION_KEY};
use serde::{Deserialize, Serialize};

const MAX_PROVENANCE_ID_BYTES: usize = 120;

/// Inert provenance for one provider-native agent session; executable paths
/// and arguments are deliberately absent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(
    clippy::struct_field_names,
    reason = "the versioned L3 schema names each provenance field explicitly"
)]
pub struct AgentSessionRecord {
    /// The plugin that declared the launched integration.
    pub plugin_id: String,
    /// The integration template that was launched.
    pub integration_id: String,
    /// The provider's own native session identifier.
    pub native_id: String,
}

impl AgentSessionRecord {
    /// Build a record, rejecting an untrusted or oversized identity.
    ///
    /// # Errors
    ///
    /// A field that is empty, oversized, or carries control characters / a
    /// leading `-` (rejected as a would-be flag by
    /// [`phux_config::integration::validate_native_session_id`]).
    pub fn new(plugin_id: &str, integration_id: &str, native_id: &str) -> Result<Self, String> {
        validate_provenance("plugin_id", plugin_id)?;
        validate_provenance("integration_id", integration_id)?;
        phux_config::integration::validate_native_session_id(native_id)
            .map_err(|err| err.to_string())?;
        Ok(Self {
            plugin_id: plugin_id.to_owned(),
            integration_id: integration_id.to_owned(),
            native_id: native_id.to_owned(),
        })
    }

    /// Encode as the `phux.agent-session/v1` wire value.
    ///
    /// # Errors
    ///
    /// Not expected for this shape; surfaced rather than unwrapped.
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        serde_json::to_vec(self)
            .map_err(|err| format!("could not encode agent session record: {err}"))
    }

    /// Parse and re-validate a `phux.agent-session/v1` value, never trusting
    /// the wire bytes as already-checked.
    ///
    /// # Errors
    ///
    /// Empty or oversized bytes, malformed JSON, an unknown field, or a
    /// field that fails [`Self::new`]'s validation.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.is_empty() || bytes.len() > MAX_AGENT_SESSION_RECORD_BYTES {
            return Err(format!(
                "invalid {RESOURCE_AGENT_SESSION_KEY}: encoded record must contain 1..={MAX_AGENT_SESSION_RECORD_BYTES} bytes"
            ));
        }
        let raw: Self = serde_json::from_slice(bytes)
            .map_err(|err| format!("invalid {RESOURCE_AGENT_SESSION_KEY} JSON: {err}"))?;
        Self::new(&raw.plugin_id, &raw.integration_id, &raw.native_id)
    }
}

fn validate_provenance(field: &str, value: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > MAX_PROVENANCE_ID_BYTES {
        return Err(format!(
            "agent session {field} must contain 1..={MAX_PROVENANCE_ID_BYTES} UTF-8 bytes"
        ));
    }
    if value.trim() != value || value.chars().any(char::is_control) {
        return Err(format!(
            "agent session {field} must be trimmed and control-free"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{ScriptSpec, agent_spawn_frame, serve_one};

    #[test]
    fn record_round_trips_and_rejects_untrusted_shape() {
        let record =
            AgentSessionRecord::new("com.phux.agents", "codex", "thread-42").expect("valid record");
        assert_eq!(
            AgentSessionRecord::parse(&record.encode().expect("encode")).expect("parse"),
            record
        );
        assert!(
            AgentSessionRecord::parse(
                br#"{"plugin_id":"p","integration_id":"i","native_id":"n","argv":["sh"]}"#
            )
            .is_err()
        );
    }

    #[test]
    fn record_rejects_oversized_or_control_bearing_identity() {
        assert!(AgentSessionRecord::new("p", "i", " line").is_err());
        assert!(AgentSessionRecord::new("p", "i", &"x".repeat(1_025)).is_err());
        assert!(AgentSessionRecord::new("p\n", "i", "native").is_err());
        assert!(AgentSessionRecord::new("p", "i", "--dangerous").is_err());
    }

    /// Run [`spawn_with_agent_session`] against `spec`; the result and the
    /// frames the server saw.
    async fn spawn_against(spec: ScriptSpec) -> (SpawnResult, Vec<FrameKind>) {
        let dir = tempfile::tempdir().expect("temp dir");
        let spec = spec.spawn_result(SpawnResult::Ok(ResourceId::local(9)));
        let (socket, server) = serve_one(dir.path(), spec);

        let mut conn = Connection::connect(&socket).await.expect("connect");
        let record = AgentSessionRecord::new("com.phux.agents", "codex", "thread-1").unwrap();
        let result = spawn_with_agent_session(&mut conn, &agent_spawn_frame(), Some(&record))
            .await
            .expect("scripted server answers");
        drop(conn);
        (result, server.await.expect("scripted server task"))
    }

    #[tokio::test]
    async fn spawn_with_agent_session_persists_and_confirms_the_record() {
        let (result, seen) = spawn_against(ScriptSpec::new()).await;
        assert_eq!(result, SpawnResult::Ok(ResourceId::local(9)));
        assert!(
            seen.iter().any(|frame| matches!(
                frame,
                FrameKind::SetMetadata { scope: Scope::Resource(id), key, .. }
                    if *id == ResourceId::local(9) && key == RESOURCE_AGENT_SESSION_KEY
            )),
            "expected the SET of the agent session record; sent {seen:?}"
        );
    }

    #[tokio::test]
    async fn spawn_with_agent_session_rolls_back_on_a_refused_write() {
        use phux_protocol::wire::frame::ErrorCode;

        let spec = ScriptSpec::new().refuse_metadata(ErrorCode::PermissionDenied, "no");
        let (result, seen) = spawn_against(spec).await;
        assert!(matches!(
            result,
            SpawnResult::Err(SpawnError::SpawnFailed(_))
        ));
        assert!(
            seen.iter().any(|frame| matches!(
                frame,
                FrameKind::Command {
                    command: Command::KillResource { terminal_id, .. },
                    ..
                } if *terminal_id == ResourceId::local(9)
            )),
            "expected the KILL_RESOURCE rollback; sent {seen:?}"
        );
    }
}
