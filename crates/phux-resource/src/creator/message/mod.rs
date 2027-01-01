//! The contract as a separate program speaks it: one JSON object a line.
//!
//! `type` names the message, in the words of the binary protocol. Bytes are
//! base64. A field a side does not know is ignored and noted; a message it
//! does not know is answered with `unsupported` and the connection stays.

mod from_creator;
mod to_creator;

use phux_core::block::Opaque;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use super::port::{Report, RunAt};
use super::text::ignored;

pub use from_creator::FromCreator;
pub use to_creator::{Asked, Limits, OnRecord, Ready, RefusedCode, ToCreator};

/// Most bytes in one line. A snapshot at its limit fits, in base64.
pub const MAX_LINE_BYTES: usize = 8 * 1024 * 1024;

/// [`Opaque`] inside a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Bytes(#[serde(with = "crate::creator::text::opaque")] pub Opaque);

/// A result as a message carries it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answered<T, E> {
    /// It worked.
    Ok(T),
    /// It did not.
    Failed(E),
}

impl<T, E> From<Result<T, E>> for Answered<T, E> {
    fn from(result: Result<T, E>) -> Self {
        match result {
            Ok(value) => Self::Ok(value),
            Err(error) => Self::Failed(error),
        }
    }
}

impl<T, E> From<Answered<T, E>> for Result<T, E> {
    fn from(answered: Answered<T, E>) -> Self {
        match answered {
            Answered::Ok(value) => Ok(value),
            Answered::Failed(error) => Err(error),
        }
    }
}

/// Everything a creator can say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToCore {
    /// About itself, or an answer.
    Said(FromCreator),
    /// About one of its runs.
    Reported(Reported),
}

/// A [`Report`] and the run it is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reported {
    /// The run.
    #[serde(flatten)]
    pub at: RunAt,
    /// What it says.
    #[serde(flatten)]
    pub report: Report,
}

/// Why a line was not a message.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum LineError {
    /// A message this side does not know. The connection stays.
    #[error("unknown message {what:?}")]
    Unsupported {
        /// Its type.
        what: String,
        /// The request in it, if there was one.
        request: Option<u32>,
    },
    /// A field that would tell core who is speaking or how to reach
    /// something. Only core knows that.
    #[error("a creator may not send {0:?}")]
    Forbidden(String),
    /// Longer than [`MAX_LINE_BYTES`].
    #[error("over {MAX_LINE_BYTES} bytes")]
    TooLong,
    /// Not a message at all.
    #[error("damaged: {0}")]
    Damaged(String),
}

/// A message, and the fields of it this side does not know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line<T> {
    /// The message.
    pub message: T,
    /// Their paths, for a log.
    pub ignored: Vec<String>,
}

/// Fields that name a way in or an identity. A proof is one too: only
/// registering takes it.
const FORBIDDEN: [&str; 7] = [
    "proof",
    "socket",
    "token",
    "credential",
    "credentials",
    "evidence",
    "authority",
];

const TO_CREATOR: &[&str] = &[
    "creator_ready",
    "creator_refused",
    "creator_replaced",
    "block_start",
    "review_start",
    "run_answered",
    "block_released",
    "block_announced",
    "block_input",
    "block_resize",
    "block_watched",
    "block_read",
    "block_call",
    "block_view",
    "credit",
    "block_answer",
    "block_save",
    "block_stop",
    "block_closed",
    "refused",
    "unsupported",
];

const FROM_CREATOR: &[&str] = &[
    "creator_register",
    "run_resumed",
    "list_done",
    "block_started",
    "block_failed",
    "start_review",
    "block_announce",
    "block_withdraw",
    "block_withdraw_external",
    "block_rebind",
    "block_result",
    "block_cut",
    "block_saved",
    "answer_taken",
    "unsupported",
];

const REPORTS: &[&str] = &[
    "block_ended",
    "block_lost",
    "block_status",
    "block_output",
    "block_keep",
    "block_event",
    "block_ask",
    "block_unask",
    "input_taken",
];

impl ToCreator {
    /// This message as a line, without its end.
    ///
    /// # Errors
    ///
    /// [`LineError`] when it can't be written as one.
    pub fn to_line(&self) -> Result<String, LineError> {
        write(self)
    }

    /// Read a line.
    ///
    /// # Errors
    ///
    /// [`LineError`] when it is not a message this build knows.
    pub fn from_line(line: &str) -> Result<Line<Self>, LineError> {
        let (value, what) = open(line)?;
        known(&value, &what, TO_CREATOR)?;
        read(&value)
    }
}

impl ToCore {
    /// This message as a line, without its end.
    ///
    /// # Errors
    ///
    /// [`LineError`] when it can't be written as one.
    pub fn to_line(&self) -> Result<String, LineError> {
        match self {
            Self::Said(said) => write(said),
            Self::Reported(reported) => write(reported),
        }
    }

    /// Read a line.
    ///
    /// # Errors
    ///
    /// [`LineError`] when it is not a message this build knows, or holds
    /// what no creator may send.
    pub fn from_line(line: &str) -> Result<Line<Self>, LineError> {
        let (value, what) = open(line)?;
        let registers = what == "creator_register";
        if let Some(name) = forbidden(&value, registers) {
            return Err(LineError::Forbidden(name));
        }
        if REPORTS.contains(&what.as_str()) {
            let line = read(&value)?;
            return Ok(Line {
                message: Self::Reported(line.message),
                ignored: line.ignored,
            });
        }
        known(&value, &what, FROM_CREATOR)?;
        let line = read(&value)?;
        Ok(Line {
            message: Self::Said(line.message),
            ignored: line.ignored,
        })
    }
}

fn write(message: &impl Serialize) -> Result<String, LineError> {
    let line = serde_json::to_string(message).map_err(|error| damaged(&error))?;
    if line.len() > MAX_LINE_BYTES {
        return Err(LineError::TooLong);
    }
    Ok(line)
}

/// A line as JSON, and its type.
fn open(line: &str) -> Result<(Value, String), LineError> {
    if line.len() > MAX_LINE_BYTES {
        return Err(LineError::TooLong);
    }
    let value: Value = serde_json::from_str(line).map_err(|error| damaged(&error))?;
    let what = value.get("type").and_then(Value::as_str);
    let what = what.ok_or_else(|| LineError::Damaged("no type".to_owned()))?;
    let what = what.to_owned();
    Ok((value, what))
}

fn known(value: &Value, what: &str, types: &[&str]) -> Result<(), LineError> {
    if types.contains(&what) {
        return Ok(());
    }
    let request = value.get("request").and_then(Value::as_u64);
    Err(LineError::Unsupported {
        what: what.to_owned(),
        request: request.and_then(|n| u32::try_from(n).ok()),
    })
}

fn read<T: Serialize + serde::de::DeserializeOwned>(value: &Value) -> Result<Line<T>, LineError> {
    let message: T = serde_json::from_value(value.clone()).map_err(|error| damaged(&error))?;
    let again = serde_json::to_value(&message).map_err(|error| damaged(&error))?;
    Ok(Line {
        message,
        ignored: ignored(value, &again),
    })
}

fn damaged(error: &serde_json::Error) -> LineError {
    LineError::Damaged(error.to_string())
}

/// The first forbidden field of a message, at any depth. What a person or a
/// schema says is text, so its words are never fields.
fn forbidden(value: &Value, registers: bool) -> Option<String> {
    match value {
        Value::Object(fields) => fields.iter().find_map(|(name, member)| {
            let bad = FORBIDDEN.contains(&name.as_str()) && !(registers && name == "proof");
            bad.then(|| name.clone())
                .or_else(|| forbidden(member, false))
        }),
        Value::Array(members) => members.iter().find_map(|member| forbidden(member, false)),
        _ => None,
    }
}
