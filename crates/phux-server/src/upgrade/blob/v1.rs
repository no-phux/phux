//! Private copies of what the blob carries from other crates, beyond the
//! organization records ([`crate::org_store::v1`], whose rules apply here
//! too). Each is converted at the edge by `#[serde(with = "as_row")]`, so
//! the wire protocol and the agent apps may rename their types without a
//! running server's blob changing.
//!
//! Which unknown values are refused, ignored or folded into another is part
//! of the format, so those serde attributes are copied with the fields.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::org_store::v1::{Key, read_text};

mod convert;

/// `org.authority`. Intake keeps its old name.
#[derive(Serialize, Deserialize)]
pub(crate) struct Authority {
    pub(crate) id: Key,
    pub(crate) inbox_session: Key,
}

/// Keys as the wire protocol spells them: a [`Key`]'s text, never all zero,
/// and one error for any text that is not that.
macro_rules! wire_keys {
    ($($name:ident),+) => {$(
        pub(crate) struct $name(pub(crate) [u8; 16]);

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                Key(self.0).serialize(serializer)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                read_text(deserializer, |text| match Key::parse(text) {
                    Ok(Key(bytes)) if bytes != [0; 16] => Ok(Self(bytes)),
                    _ => Err(concat!("invalid ", stringify!($name))),
                })
            }
        }
    )+};
}
wire_keys!(AuthorityId, ResourceKey);

#[derive(Serialize, Deserialize)]
pub(crate) enum ResourceId {
    Local { id: u32 },
    Satellite { host: String, id: u32 },
}

/// `panes.asked`.
#[derive(Serialize, Deserialize)]
pub(crate) struct AskedState {
    pub(crate) source: AskedSource,
    pub(crate) payload: AskedPayload,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AskedSource {
    Scrape,
    Sentinel,
    Hook,
    Stream,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct AskedPayload {
    pub(crate) id: String,
    pub(crate) question: String,
    pub(crate) suggestions: Vec<String>,
    pub(crate) elapsed_seconds: Option<u64>,
    #[serde(default)]
    pub(crate) resource: Option<ResourceId>,
}

/// `panes.agent_record.marks`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
#[expect(clippy::struct_excessive_bools, reason = "the stored fields")]
pub(crate) struct Marks {
    pub(crate) declared: bool,
    pub(crate) detector_owned: bool,
    pub(crate) explicit_identity: bool,
    pub(crate) explicit_kind: bool,
}

/// `agent_sessions.native_publications`.
#[derive(Serialize, Deserialize)]
pub(crate) struct NativeAppendAccepted {
    pub(crate) identity: NativeAppendIdentity,
    pub(crate) accepted: AppendAccepted,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct NativeAppendIdentity {
    pub(crate) id: u64,
    pub(crate) fingerprint: String,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct AppendAccepted {
    pub(crate) first_seq: u64,
    pub(crate) last_seq: u64,
    pub(crate) ts_ms: u64,
    pub(crate) evidence: Option<StreamEvidence>,
    pub(crate) ask: Option<StreamAsk>,
}

#[derive(Serialize, Deserialize)]
pub(crate) enum StreamEvidence {
    Working,
    Blocked,
    Done,
    Retract,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct StreamAsk {
    pub(crate) id: String,
    pub(crate) question: String,
    pub(crate) suggestions: Vec<String>,
}

/// `native_agents.launch`.
#[derive(Serialize, Deserialize)]
pub(crate) struct SpawnNativeAgent {
    pub(crate) session: String,
    pub(crate) backend: String,
    pub(crate) provider: String,
    pub(crate) command: Vec<String>,
    pub(crate) cwd: Option<String>,
    pub(crate) env: BTreeMap<String, String>,
    #[serde(default)]
    pub(crate) native_id: Option<String>,
    #[serde(default)]
    pub(crate) guardian: Option<ResourceId>,
    #[serde(default)]
    pub(crate) guardian_key: Option<ResourceKey>,
    #[serde(default)]
    pub(crate) guardian_expected: Option<u64>,
}

/// `native_agents.operations.*.command`.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NativeCommand {
    pub(crate) operation_id: u64,
    pub(crate) activation: String,
    pub(crate) intent: NativeIntent,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum NativeIntent {
    Prompt {
        text: String,
    },
    Interrupt {
        turn_id: String,
    },
    Answer {
        question_id: String,
        response: Value,
    },
    AnswerExact {
        question: QuestionRef,
        response: Value,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct QuestionRef {
    pub(crate) authority: AuthorityId,
    pub(crate) conversation: ResourceKey,
    pub(crate) activation: String,
    pub(crate) id: String,
    pub(crate) revision: String,
}

/// `native_agents.operations.*.result`.
#[derive(Serialize, Deserialize)]
pub(crate) struct NativeCommandResult {
    pub(crate) operation_id: u64,
    pub(crate) disposition: NativeDisposition,
    pub(crate) detail: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum NativeDisposition {
    Admitted,
    Queued,
    Completed,
    Refused,
    /// Also any value this image has no name for.
    #[serde(other)]
    Unknown,
}

/// `native_agents.publications`.
#[derive(Serialize, Deserialize)]
pub(crate) struct NativePublication {
    pub(crate) id: u64,
    pub(crate) fingerprint: String,
    pub(crate) receipt: Option<NativePublicationReceipt>,
    pub(crate) view: Option<NativeView>,
}

/// `native_agents.publications.receipt`.
#[derive(Serialize, Deserialize)]
pub(crate) struct NativePublicationReceipt {
    pub(crate) publication_id: u64,
    pub(crate) first_seq: u64,
    pub(crate) last_seq: u64,
}

/// `native_agents.view` and `native_agents.publications.view`.
#[derive(Serialize, Deserialize)]
pub(crate) struct NativeView {
    pub(crate) activation: String,
    pub(crate) backend: String,
    pub(crate) capabilities: NativeCapabilities,
    pub(crate) connected: bool,
    pub(crate) turn_id: Option<String>,
    pub(crate) provider_session_id: Option<String>,
    pub(crate) questions: Vec<NativeQuestion>,
}

#[derive(Serialize, Deserialize)]
#[expect(clippy::struct_excessive_bools, reason = "the stored fields")]
pub(crate) struct NativeCapabilities {
    pub(crate) prompt: bool,
    pub(crate) interrupt: bool,
    pub(crate) questions: bool,
    pub(crate) follow_up: bool,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct NativeQuestion {
    pub(crate) id: String,
    pub(crate) kind: String,
    pub(crate) title: String,
    pub(crate) message: String,
    pub(crate) options: Vec<NativeOption>,
    pub(crate) questions: Vec<NativeQuestionItem>,
    pub(crate) fields: Value,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct NativeQuestionItem {
    pub(crate) id: String,
    pub(crate) question: String,
    pub(crate) header: String,
    pub(crate) options: Vec<NativeOption>,
    pub(crate) multi: bool,
    pub(crate) recommended: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct NativeOption {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) description: Option<String>,
}

#[cfg(test)]
mod tests;
