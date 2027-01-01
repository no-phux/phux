//! The records of an agent's session: `AgentEventsJsonlV1`, one JSON object a line.

use serde_json::Value;

use crate::agent_transcript::TranscriptEntry;

/// Upper bound on one record line including its LF terminator, matching the producer.
pub const MAX_RECORD_BYTES: usize = 16 * 1024;

/// The `type` of one record. Open on decode: a newer producer's type is
/// retained as [`Self::Unknown`] rather than rejected, since the closed set
/// is enforced by the server on append, not by the consumer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentEventKind {
    /// The provider session opened; `data` may carry `provider` and `native_id`.
    SessionStart,
    /// A human prompt was submitted (`data.length` only by default).
    Prompt,
    /// A tool call began (`data.tool_name`).
    ToolStart,
    ToolEnd,
    /// A provider notification (`data.kind`).
    Notification,
    /// The agent is blocked on a human answer.
    Ask,
    Stop,
    SessionEnd,
    /// An explicit lifecycle state (`data.state`).
    State,
    /// Opt-in raw provider payload.
    ProviderRaw,
    /// A type this build does not know.
    Unknown(String),
}

impl AgentEventKind {
    /// Decode the wire `type` word.
    #[must_use]
    pub fn parse(word: &str) -> Self {
        match word {
            "session_start" => Self::SessionStart,
            "prompt" => Self::Prompt,
            "tool_start" => Self::ToolStart,
            "tool_end" => Self::ToolEnd,
            "notification" => Self::Notification,
            "ask" => Self::Ask,
            "stop" => Self::Stop,
            "session_end" => Self::SessionEnd,
            "state" => Self::State,
            "provider_raw" => Self::ProviderRaw,
            other => Self::Unknown(other.to_owned()),
        }
    }

    /// The wire `type` word.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::SessionStart => "session_start",
            Self::Prompt => "prompt",
            Self::ToolStart => "tool_start",
            Self::ToolEnd => "tool_end",
            Self::Notification => "notification",
            Self::Ask => "ask",
            Self::Stop => "stop",
            Self::SessionEnd => "session_end",
            Self::State => "state",
            Self::ProviderRaw => "provider_raw",
            Self::Unknown(word) => word,
        }
    }
}

/// One decoded `AgentEventsJsonlV1` record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentEventRecord {
    /// Server-assigned stream sequence.
    pub seq: u64,
    /// Server-assigned append time, milliseconds since the Unix epoch.
    pub ts_ms: u64,
    pub kind: AgentEventKind,
    /// The type-specific payload; an empty object when absent.
    pub data: Value,
}

impl AgentEventRecord {
    /// The `phux.transcript/v1` entry this record carries, when it is a
    /// `provider_raw` record in that convention.
    #[must_use]
    pub fn transcript_entry(&self) -> Option<TranscriptEntry> {
        if self.kind != AgentEventKind::ProviderRaw {
            return None;
        }
        TranscriptEntry::from_data(&self.data)
    }
}

/// Why a stream payload could not be decoded into records.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AgentRecordError {
    /// A line exceeded [`MAX_RECORD_BYTES`].
    #[error("agent record of {0} bytes exceeds the {MAX_RECORD_BYTES} byte limit")]
    Oversize(usize),
    #[error("agent record is not valid JSON: {0}")]
    Json(String),
    #[error("agent record is not a JSON object")]
    NotAnObject,
    /// A required field was missing or had the wrong type.
    #[error("agent record is missing field `{0}`")]
    MissingField(&'static str),
}

/// Decode every complete line of `bytes`.
///
/// Empty lines (including the trailing newline) are skipped. A payload with
/// no records at all decodes to an empty vector.
/// An optional missing final LF is tolerated, but still counts toward the
/// record bound. Whitespace counts before trimming, including on blank lines.
///
/// # Errors
/// Any malformed line fails the whole payload; the caller retires the
/// stream generation rather than skipping the line, so a frontend never sees
/// a log with a silent hole in it.
pub fn parse_records(bytes: &[u8]) -> Result<Vec<AgentEventRecord>, AgentRecordError> {
    let mut records = Vec::new();
    for line in bytes.split(|byte| *byte == b'\n') {
        let wire_length = line.len().saturating_add(1);
        if wire_length > MAX_RECORD_BYTES {
            return Err(AgentRecordError::Oversize(wire_length));
        }
        let line = trim_ascii(line);
        if line.is_empty() {
            continue;
        }
        records.push(parse_record(line)?);
    }
    Ok(records)
}

fn trim_ascii(line: &[u8]) -> &[u8] {
    let start = line
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .unwrap_or(line.len());
    let end = line
        .iter()
        .rposition(|byte| !byte.is_ascii_whitespace())
        .map_or(start, |index| index + 1);
    &line[start..end]
}

fn parse_record(line: &[u8]) -> Result<AgentEventRecord, AgentRecordError> {
    let value: Value =
        serde_json::from_slice(line).map_err(|error| AgentRecordError::Json(error.to_string()))?;
    let Value::Object(mut object) = value else {
        return Err(AgentRecordError::NotAnObject);
    };
    let seq = object
        .get("seq")
        .and_then(Value::as_u64)
        .ok_or(AgentRecordError::MissingField("seq"))?;
    let ts_ms = object
        .get("ts_ms")
        .and_then(Value::as_u64)
        .ok_or(AgentRecordError::MissingField("ts_ms"))?;
    let kind = object
        .get("type")
        .and_then(Value::as_str)
        .map(AgentEventKind::parse)
        .ok_or(AgentRecordError::MissingField("type"))?;
    let data = match object.remove("data") {
        None | Some(Value::Null) => Value::Object(serde_json::Map::new()),
        Some(data @ Value::Object(_)) => data,
        Some(_) => return Err(AgentRecordError::MissingField("data")),
    };
    Ok(AgentEventRecord {
        seq,
        ts_ms,
        kind,
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(seq: u64, kind: &str, data: &str) -> String {
        format!(
            "{{\"seq\":{seq},\"ts_ms\":{},\"type\":\"{kind}\",\"data\":{data}}}\n",
            seq * 10
        )
    }

    #[test]
    fn parses_multiple_lines_and_skips_blanks() {
        let payload = format!(
            "{}\n{}",
            line(
                1,
                "session_start",
                r#"{"provider":"claude","native_id":"abc"}"#
            ),
            line(2, "prompt", r#"{"length":12}"#)
        );
        let records = parse_records(payload.as_bytes()).expect("parse");
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].kind, AgentEventKind::SessionStart);
        assert_eq!(records[0].data["provider"], "claude");
        assert_eq!(records[1].seq, 2);
        assert_eq!(records[1].kind, AgentEventKind::Prompt);
    }

    #[test]
    fn missing_data_defaults_to_an_empty_object() {
        let records = parse_records(br#"{"seq":1,"ts_ms":1,"type":"stop"}"#).expect("parse");
        assert_eq!(records[0].data, Value::Object(serde_json::Map::new()));
    }

    #[test]
    fn unknown_type_is_retained_not_rejected() {
        let records = parse_records(line(3, "future_thing", "{}").as_bytes()).expect("parse");
        assert_eq!(
            records[0].kind,
            AgentEventKind::Unknown("future_thing".to_owned())
        );
        assert_eq!(records[0].kind.as_str(), "future_thing");
    }

    #[test]
    fn malformed_lines_fail_the_payload() {
        assert_eq!(
            parse_records(b"[1,2,3]"),
            Err(AgentRecordError::NotAnObject)
        );
        assert_eq!(
            parse_records(br#"{"ts_ms":1,"type":"stop"}"#),
            Err(AgentRecordError::MissingField("seq"))
        );
        assert_eq!(
            parse_records(br#"{"seq":1,"ts_ms":1}"#),
            Err(AgentRecordError::MissingField("type"))
        );
        assert!(matches!(
            parse_records(b"{not json"),
            Err(AgentRecordError::Json(_))
        ));
        let oversize = format!(
            "{{\"seq\":1,\"ts_ms\":1,\"type\":\"stop\",\"data\":{{\"pad\":\"{}\"}}}}",
            "x".repeat(MAX_RECORD_BYTES)
        );
        assert!(matches!(
            parse_records(oversize.as_bytes()),
            Err(AgentRecordError::Oversize(_))
        ));
    }

    #[test]
    fn transcript_entries_are_recognized_only_on_provider_raw() {
        let data = r#"{"provider":"pi","schema":"phux.transcript/v1","entry":{"id":"a-1","role":"assistant","text":"hi","truncated":false,"final":false}}"#;
        let raw = parse_records(line(1, "provider_raw", data).as_bytes()).expect("parse");
        let entry = raw[0].transcript_entry().expect("a transcript entry");
        assert_eq!(entry.id, "a-1");
        assert!(!entry.is_final);
        let elsewhere = parse_records(line(2, "notification", data).as_bytes()).expect("parse");
        assert_eq!(elsewhere[0].transcript_entry(), None);
        let opaque = parse_records(line(3, "provider_raw", r#"{"session_id":"s"}"#).as_bytes())
            .expect("parse");
        assert_eq!(opaque[0].transcript_entry(), None);
    }
}
