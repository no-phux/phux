//! The agent-ask round trip: [`report`] a pending question (the ADR-0036
//! hook ingress), and answer one ([`parse_ask_title`] + [`deliver_answer`])
//! with a choice the asking agent published (ADR-0035).
//!
//! A title ask is read from the pane's live title; a reported one sets no
//! title, so [`reported`] reads it from the server's own ask state, and
//! [`withdraw`] closes it once answered (a title ask closes itself).

/// `phux_ask`'s arguments. The bounds are the server's, so a call it would
/// refuse is refused before the dial.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskRequest {
    /// Target selector.
    pub target: String,
    /// Stable question id for answer correlation.
    #[schemars(length(max = 128))]
    pub id: String,
    /// Human-facing question text.
    #[schemars(length(max = 4096))]
    pub question: String,
    /// Suggested answers in display order.
    #[serde(default)]
    #[schemars(length(max = 16), inner(length(max = 512)))]
    pub suggestions: Vec<String>,
    /// Seconds the agent has already been waiting.
    pub elapsed_seconds: Option<u64>,
    /// A screen for the person to open to answer: a document resource such
    /// as a `pixel_surface`, by id (`@7` or `host/@7`).
    pub surface: Option<String>,
    /// Wait for the answer and return it as `answer`. Needs a 2.0 server,
    /// which types an answer into no pane.
    pub wait: Option<bool>,
    /// With `wait`, how long at most. The question stays open then.
    pub timeout_secs: Option<u64>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// The `phux ask --json` document and `phux_ask`'s output: the `asked`
/// event as reported.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct AskedDocument<'a> {
    /// Document version.
    pub schema_version: crate::agent::document::V1,
    /// Always `asked`.
    #[schemars(schema_with = "asked")]
    pub event: &'static str,
    /// The asking pane.
    pub terminal: String,
    /// Stable question id.
    pub id: &'a str,
    /// The question text.
    pub question: &'a str,
    /// Suggested answers, in display order.
    pub suggestions: &'a [String],
    /// Seconds the agent had already waited.
    pub elapsed_seconds: Option<u64>,
    /// The screen to open to answer, when the ask named one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
}

fn asked(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": "string", "const": "asked" })
}

pub use phux_client_core::ask::{
    AskMarker, MAX_ANSWER_BYTES, QUESTION_CLOSED, answer_text_refusal, parse_ask_title,
};

#[cfg(test)]
mod tests {}
