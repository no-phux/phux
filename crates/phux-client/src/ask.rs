//! The agent-ask round trip: [`report`] a pending question (the ADR-0036
//! hook ingress), and answer one ([`parse_ask_title`] + [`deliver_answer`])
//! with a choice the asking agent published (ADR-0035).
//!
//! A title ask is read from the pane's live title; a reported one sets no
//! title, so [`reported`] reads it from the server's own ask state, and
//! [`withdraw`] closes it once answered (a title ask closes itself).

use std::path::Path;

use phux_protocol::ResourceId;
use phux_protocol::ids::InputOperationId;
use phux_protocol::input::InputEvent;
use phux_protocol::input::paste::{PasteEvent, PasteTrust};
use phux_protocol::native_agent::questions::{CurrentQuestion, PtyQuestionSource, QuestionTarget};
use phux_protocol::wire::frame::{Command, CommandResult, ErrorCode};

use crate::agent_prompt::{ApplyVerdict, apply_input_once};
use crate::attach::AttachError;
use crate::attach::connection::Connection;
use crate::attach::input::StdinParser;
use crate::native_agent::{ClientError, questions};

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

impl AskedPayload {
    /// The document reporting this ask from `pane`.
    #[must_use]
    pub fn document(&self, pane: &ResourceId) -> AskedDocument<'_> {
        AskedDocument {
            schema_version: crate::agent::document::V1,
            event: "asked",
            terminal: crate::selector::format_terminal_id(pane),
            id: &self.id,
            question: &self.question,
            suggestions: &self.suggestions,
            elapsed_seconds: self.elapsed_seconds,
            surface: self
                .resource
                .as_ref()
                .map(crate::selector::format_terminal_id),
        }
    }
}

fn asked(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": "string", "const": "asked" })
}

/// Payload reported by an opt-in agent ask hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskedPayload {
    /// Stable question id for answer correlation.
    pub id: String,
    /// Human-facing question text.
    pub question: String,
    /// Suggested answers, in display order.
    pub suggestions: Vec<String>,
    /// Optional seconds the agent has already been waiting.
    pub elapsed_seconds: Option<u64>,
    /// A document resource to open to answer, if any.
    pub resource: Option<ResourceId>,
}

/// The resource a `--surface` / `surface` value names: an explicit `@N` or
/// `host/@N`, since a document has no session path. The server checks it
/// is a document.
///
/// # Errors
///
/// The value is not a resource id.
pub fn parse_surface(raw: &str) -> Result<ResourceId, String> {
    crate::selector::parse(raw)
        .ok()
        .and_then(|selector| selector.explicit_id())
        .ok_or_else(|| format!("surface must be a resource id like @7, not '{raw}'"))
}

/// Report an agent ask for `pane` and wait for the server acknowledgement.
///
/// The server validates the payload and broadcasts `AgentEvent::Asked` to the
/// existing event stream. This function does not attach, resize, or write to
/// the target PTY.
///
/// # Errors
///
/// Returns [`AttachError`] on connect/transport/protocol failure, unknown
/// target pane, or server-side payload rejection.
pub async fn report(
    socket: &Path,
    pane: ResourceId,
    payload: AskedPayload,
) -> Result<(), AttachError> {
    // On the wire an empty question withdraws one ([`withdraw`]).
    if payload.question.trim().is_empty() {
        return Err(AttachError::refusal(
            ErrorCode::InvalidCommand,
            "asked question must not be empty".to_owned(),
        ));
    }
    let mut conn = Connection::connect(socket).await?;
    // This fresh connection never subscribes, so nothing interleaves.
    match conn
        .request(
            1,
            Command::ReportAsked {
                terminal_id: pane,
                id: payload.id,
                question: payload.question,
                suggestions: payload.suggestions,
                elapsed_seconds: payload.elapsed_seconds,
                resource: payload.resource,
            },
        )
        .await?
        .into_result_ignoring_interleaved()
    {
        CommandResult::Ok => Ok(()),
        CommandResult::Error { code, message } => Err(AttachError::refusal(code, message)),
        other => Err(AttachError::Protocol(crate::explain::explain_unexpected(
            "REPORT_ASKED",
            &other,
        ))),
    }
}

/// The question [`report`]ed on `pane` and still open, if any. `None` too
/// when the server predates the read or will not answer it.
///
/// Only a reported ask: the other sources either have a title to read, or
/// come from a stream whose prompt is not answered by typing a line.
pub async fn reported(
    conn: &mut Connection,
    pane: &ResourceId,
) -> Result<Option<AskMarker>, AttachError> {
    let target = QuestionTarget::Handle {
        resource: pane.clone(),
    };
    match questions::current_over(conn, target).await {
        Ok(current) => Ok(current.questions.into_iter().find_map(reported_marker)),
        Err(ClientError::Transport(error)) => Err(error),
        Err(_) => Ok(None),
    }
}

fn reported_marker(question: CurrentQuestion) -> Option<AskMarker> {
    match question {
        CurrentQuestion::PtyEvidence {
            source: PtyQuestionSource::Hook,
            id,
            question,
            suggestions,
            ..
        } => Some(AskMarker {
            id,
            question,
            suggestions: phux_protocol::text::plain_answers(suggestions),
        }),
        _ => None,
    }
}

/// Withdraw the question `id` [`report`]ed on `pane`: the server drops it and
/// clears the pane's asked flag, unless another question took its place.
///
/// # Errors
///
/// Transport failure, or the refusal of a server that predates withdrawal.
pub async fn withdraw(
    conn: &mut Connection,
    pane: ResourceId,
    id: String,
) -> Result<(), AttachError> {
    let command = Command::ReportAsked {
        terminal_id: pane,
        id,
        question: String::new(),
        suggestions: Vec::new(),
        elapsed_seconds: None,
        resource: None,
    };
    match conn
        .request(1, command)
        .await?
        .into_result_ignoring_interleaved()
    {
        CommandResult::Error { code, message } => Err(AttachError::refusal(code, message)),
        _ => Ok(()),
    }
}

/// Whether whatever asked `pane` is gone, per the server's occupant record
/// ([`PaneOccupantRecord::asker_gone`]): a typed answer would run as a
/// command. `false` when the record is absent or unreadable.
///
/// [`PaneOccupantRecord::asker_gone`]: crate::agent_meta::PaneOccupantRecord::asker_gone
///
/// # Errors
///
/// Transport failure.
pub async fn asker_gone(conn: &mut Connection, pane: &ResourceId) -> Result<bool, AttachError> {
    use crate::agent_meta::{RESOURCE_PANE_OCCUPANT_KEY, parse_pane_occupant};
    use crate::attach::connection::Answer;
    use phux_protocol::wire::frame::Scope;
    let scope = Scope::Resource(pane.clone());
    let reply = (conn.request_metadata(1, scope, RESOURCE_PANE_OCCUPANT_KEY.to_owned())).await?;
    Ok(match reply.into_parts().0 {
        Answer::Ok(Some(bytes)) => parse_pane_occupant(&bytes).is_some_and(|o| o.asker_gone()),
        _ => false,
    })
}

pub use phux_client_core::ask::{
    AskMarker, MAX_ANSWER_BYTES, QUESTION_CLOSED, answer_text_refusal, parse_ask_title,
};

/// The input batch that answers an ask with `text`: one trusted paste, then
/// Enter.
///
/// Not [`crate::send_keys::events_for`], which would read an answer like `up`
/// as an arrow key. Enter last means a partial write can only lose
/// the submission (ADR-0076).
#[must_use]
pub fn answer_events(text: &str) -> Vec<InputEvent> {
    let mut parser = StdinParser::default();
    let mut events = vec![InputEvent::Paste(PasteEvent {
        trust: PasteTrust::Trusted,
        data: text.as_bytes().to_vec(),
    })];
    events.extend(parser.feed(b"\r"));
    events.extend(parser.flush());
    events
}

/// Deliver `text` as the answer to `pane`'s pending ask, over `conn`, with
/// one acknowledged [`apply_input_once`] (the verdict table `agent prompt`
/// uses).
///
/// `operation_id` must come from a CSPRNG: it keys the server's dedupe
/// horizon. The caller reads the title and writes the answer on the same
/// connection, so nothing can interleave between check and write. A
/// [`ApplyVerdict::Busy`] is surfaced, not retried: the liveness check would
/// go stale during a backoff.
///
/// # Errors
///
/// Transport failure. A server refusal is an [`ApplyVerdict`], not an error.
pub async fn deliver_answer(
    conn: &mut Connection,
    pane: &ResourceId,
    operation_id: InputOperationId,
    request_id: u32,
    text: &str,
) -> Result<ApplyVerdict, AttachError> {
    let (verdict, interleaved) =
        apply_input_once(conn, pane, operation_id, answer_events(text), request_id).await?;
    // Unsubscribed: anything interleaved would be a server bug.
    debug_assert!(
        interleaved.is_empty(),
        "unsubscribed connection received {interleaved:?} ahead of the APPLY_INPUT ack",
    );
    Ok(verdict)
}

#[cfg(test)]
mod tests {
    use super::answer_events;
    use phux_protocol::input::InputEvent;
    use phux_protocol::input::paste::PasteTrust;

    /// A surface is named by id; a session path names no document.
    #[test]
    fn a_surface_is_a_resource_id() {
        use phux_protocol::ResourceId;
        assert_eq!(super::parse_surface("@7"), Ok(ResourceId::local(7)));
        assert_eq!(
            super::parse_surface("mini/@7"),
            Ok(ResourceId::satellite("mini", 7))
        );
        for raw in ["work", "work:1.0", ".", "@x", ""] {
            assert!(super::parse_surface(raw).is_err(), "{raw}");
        }
    }

    /// The answer is typed verbatim, never re-interpreted as a key spec: `up`
    /// is a word here, not `ESC [ A`.
    #[test]
    fn an_answer_that_looks_like_a_key_spec_is_still_typed_as_text() {
        for answer in ["up", "esc", "space", "C-c", "yes"] {
            let events = answer_events(answer);
            assert_eq!(events.len(), 2, "{answer}: paste + Enter");
            match &events[0] {
                InputEvent::Paste(paste) => {
                    assert_eq!(paste.trust, PasteTrust::Trusted);
                    assert_eq!(paste.data, answer.as_bytes());
                }
                other => panic!("{answer}: expected a paste first, got {other:?}"),
            }
            assert!(
                matches!(events[1], InputEvent::Key(_)),
                "{answer}: the submission must be a real key event"
            );
        }
    }
}
