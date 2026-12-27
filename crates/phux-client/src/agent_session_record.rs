//! `phux.agent-session/v1` provenance and the spawn-with-provenance wire work.
//!
//! The record is inert, terminal-scoped provenance (`plugin_id`,
//! `integration_id`, `native_id`) that `workspace save` archives and
//! `workspace restore` replays by re-resolving the integration's argv.
//!
//! Not `phux.agent/v1` ([`crate::agent_meta`]) and not the `AgentSession`
//! resource kind ([`crate::agent_session`]).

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

    #[test]
    fn record_rejects_oversized_or_control_bearing_identity() {
        assert!(AgentSessionRecord::new("p", "i", " line").is_err());
        assert!(AgentSessionRecord::new("p", "i", &"x".repeat(1_025)).is_err());
        assert!(AgentSessionRecord::new("p\n", "i", "native").is_err());
        assert!(AgentSessionRecord::new("p", "i", "--dangerous").is_err());
    }
}
