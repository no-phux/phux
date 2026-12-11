//! The server's copy of the `phux.agent/v1` record shape
//! (`docs/agents.md#agent-states`), duplicated from `phux-client` (no dependency).
//!
//! `metadata_set` dedups on byte equality, so field order (`name`, `kind`,
//! `state`, `attention`, `session`) and the skip set are pinned by tests.

use serde::{Deserialize, Serialize};

/// The `phux.agent/v1` record. `state` is an open-vocabulary word, always
/// emitted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRecordJson {
    /// Human-facing agent name. REQUIRED and non-empty per the spec.
    pub name: String,
    /// Open-vocabulary kind slug, e.g. `"claude"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Lifecycle word: `unknown` | `idle` | `working` | `blocked` | `done`.
    #[serde(default)]
    pub state: String,
    /// Never set by the detector (derived from `state` when absent);
    /// preserved when a human declared it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attention: Option<String>,
    /// Free-form association label (fleet / job name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

impl AgentRecordJson {
    /// Decode a stored record; `None` for anything not a JSON object.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
        if !value.is_object() {
            return None;
        }
        serde_json::from_value(value).ok()
    }

    /// Encode to the UTF-8 JSON bytes `SET_METADATA` carries.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// Whether storing `after` over `before` means an agent just started in
    /// the pane: none was declared, the last one was withdrawn (`unknown`),
    /// or another kind took over. State changes of a running agent are not.
    #[must_use]
    pub fn starts_agent(before: Option<&[u8]>, after: &[u8]) -> bool {
        let Some(after) = Self::decode(after) else {
            return false;
        };
        match before.and_then(Self::decode) {
            None => true,
            Some(before) => {
                (matches!(before.state.as_str(), "" | "unknown") && after.state != before.state)
                    || before.kind != after.kind
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::AgentRecordJson;

    /// Re-encoding a decoded record is stable — the property the dedup
    /// actually relies on.
    #[test]
    fn encode_decode_roundtrips_byte_for_byte() {
        let bytes = br#"{"name":"claude","kind":"claude","state":"idle","session":"fleet-1"}"#;
        let record = AgentRecordJson::decode(bytes).expect("decodes");
        assert_eq!(record.encode(), bytes.to_vec());
    }

    /// `phux snapshot --since-agent` reads from the latest start: a first
    /// record, a return after withdrawal, or a new kind restart the window;
    /// a running agent changing state does not.
    #[test]
    fn starts_agent_marks_only_a_new_occupant() {
        let working = br#"{"name":"claude","kind":"claude","state":"working"}"#;
        let idle = br#"{"name":"claude","kind":"claude","state":"idle"}"#;
        let withdrawn = br#"{"name":"claude","kind":"claude","state":"unknown"}"#;
        let codex = br#"{"name":"codex","kind":"codex","state":"idle"}"#;
        assert!(AgentRecordJson::starts_agent(None, working));
        assert!(AgentRecordJson::starts_agent(Some(withdrawn), working));
        assert!(AgentRecordJson::starts_agent(Some(idle), codex));
        assert!(!AgentRecordJson::starts_agent(Some(idle), working));
        assert!(!AgentRecordJson::starts_agent(Some(working), withdrawn));
        assert!(!AgentRecordJson::starts_agent(None, b"busy"));
    }

    #[test]
    fn optional_fields_are_skipped_when_absent() {
        let record = AgentRecordJson {
            name: "codex".to_owned(),
            kind: None,
            state: "idle".to_owned(),
            attention: None,
            session: None,
        };
        assert_eq!(
            String::from_utf8(record.encode()).expect("utf8"),
            r#"{"name":"codex","state":"idle"}"#
        );
    }
}

#[cfg(test)]
mod frozen {
    #[test]
    fn agent_record() {
        phux_frozen::json::<super::AgentRecordJson>("agent-record").check();
    }
}
