//! The contract as a separate program speaks it: one JSON object a line.
//!
//! `type` names the message, in the words of the binary protocol. Bytes are
//! base64. A field a side does not know is ignored and noted; a message it
//! does not know is answered with `unsupported` and the connection stays.

use phux_core::ProcIdentity;
use phux_core::block::{
    BlockKey, BlockRef, CreatorGeneration, ExternalId, FlavorName, HostKey, Opaque, RunId, RunState,
};
use phux_core::{InstanceId, OperationId};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use super::ask::{Answer, AnswerVerdict};
use super::call::{Call, CallFailed, StartFailed};
use super::input::Input;
use super::linked::{Review, Start};
use super::output::{Cut, OpenView, ViewFailed};
use super::port::{Announce, Announced, Report, RunAt, Withdrawn};
use super::tag::AskId;
use super::text::ignored;
use super::values::{Refused, Size, Stop};

/// Most bytes in one line. A snapshot at its limit fits, in base64.
pub const MAX_LINE_BYTES: usize = 8 * 1024 * 1024;

/// What core says to a creator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToCreator {
    /// It is registered.
    CreatorReady(Ready),
    /// It is not, and the connection ends.
    CreatorRefused {
        /// Everything wrong with what it declared.
        why: Vec<String>,
    },
    /// Start a run. Answered with `block_started` or `block_failed`.
    BlockStart {
        /// The registration that will own it.
        generation: CreatorGeneration,
        /// The run.
        start: Box<Start>,
    },
    /// Say what saved options would run. Answered with `start_review`.
    ReviewStart {
        /// Names the answer.
        request: u32,
        /// The flavor.
        flavor: FlavorName,
        /// The options.
        #[serde(with = "super::text::opaque")]
        saved: Opaque,
    },
    /// An answer to `block_announce`.
    BlockAnnounced {
        /// What was announced.
        external: ExternalId,
        /// What became of it.
        answer: Answered<Announced, Refused>,
    },
    /// Input.
    BlockInput {
        /// The run.
        #[serde(flatten)]
        at: RunAt,
        /// The input. One with an operation is answered with `input_taken`.
        input: Input,
    },
    /// A new size.
    BlockResize {
        /// The run.
        #[serde(flatten)]
        at: RunAt,
        /// The size.
        size: Size,
    },
    /// Use a method that changes nothing. Answered with `block_result`.
    BlockRead(Asked),
    /// Use a method that changes something. Answered with `block_result`.
    BlockCall(Asked),
    /// A viewer wants a stream. Answered with `block_cut`.
    BlockView {
        /// Names the answer.
        request: u32,
        /// The run.
        #[serde(flatten)]
        at: RunAt,
        /// What it wants.
        view: OpenView,
    },
    /// Room for this many more bytes of output bodies.
    Credit {
        /// How many.
        bytes: u64,
    },
    /// An answer to a question. Answered with `answer_taken`.
    BlockAnswer {
        /// The run that asked.
        #[serde(flatten)]
        at: RunAt,
        /// The answer.
        answer: Box<Answer>,
    },
    /// Say what a later run would need. Answered with `block_saved`.
    BlockSave {
        /// Names the answer.
        request: u32,
        /// The run.
        #[serde(flatten)]
        at: RunAt,
    },
    /// Stop. Answered with `block_ended` when it has. Also sent when the
    /// server stops for good; one that only replaces itself says nothing and
    /// the connection drops.
    BlockStop {
        /// The run.
        #[serde(flatten)]
        at: RunAt,
        /// How.
        how: Stop,
    },
    /// Someone closed it here. Nothing more about it is heard.
    BlockClosed {
        /// The run.
        #[serde(flatten)]
        at: RunAt,
    },
    /// Something it said was not taken: it named an old run, an undeclared
    /// output, or a block that is not its own.
    Refused {
        /// The type of the message.
        what: String,
        /// Why.
        why: String,
    },
    /// This phux does not know that message.
    Unsupported {
        /// Its type.
        what: String,
    },
}

/// What a creator learns when it is registered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ready {
    /// This registration. Already stored, and higher than every earlier one.
    pub generation: CreatorGeneration,
    /// The host.
    pub host: HostKey,
    /// The server process.
    pub server: InstanceId,
    /// How much it may send.
    pub limits: Limits,
    /// The runs core has it down for. It resumes those it still holds and
    /// then says `list_done`.
    pub runs: Vec<OnRecord>,
}

/// How much a creator may send.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// Bytes in one line.
    pub line: u64,
    /// Bytes in one record.
    pub record: u64,
    /// Bytes in one snapshot.
    pub snapshot: u64,
    /// Bytes of output bodies before it must wait for `credit`.
    pub output: u64,
}

/// A run core has a creator down for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnRecord {
    /// The block.
    pub block: BlockRef,
    /// The run.
    pub run: RunId,
    /// What it is.
    pub flavor: FlavorName,
    /// The creator's own id for it, if it was announced.
    #[serde(default)]
    pub external: Option<ExternalId>,
    /// What core last knew.
    pub state: RunState,
}

/// A method in use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    /// Names the answer.
    pub request: u32,
    /// The run it is asked of, or nothing for the creator itself.
    #[serde(default)]
    pub of: Option<RunAt>,
    /// The use.
    pub call: Call,
}

/// What a creator says to core, apart from what it says about a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FromCreator {
    /// The first message on a connection.
    CreatorRegister {
        /// What it declares, read by [`super::Declaration::read`].
        declaration: Value,
        /// Its last registration, if it remembers one. Core then has it down
        /// for that one's runs, and otherwise for every run nobody holds.
        #[serde(default)]
        last: Option<CreatorGeneration>,
    },
    /// It still holds a run, which this registration owns from now on.
    RunResumed {
        /// The run.
        #[serde(flatten)]
        at: RunAt,
        /// Its process.
        #[serde(default)]
        proc: Option<ProcIdentity>,
    },
    /// Everything that still exists has been announced or resumed.
    ListDone {
        /// The registration.
        generation: CreatorGeneration,
    },
    /// A run started.
    BlockStarted {
        /// The run.
        #[serde(flatten)]
        at: RunAt,
        /// Its process.
        #[serde(default)]
        proc: Option<ProcIdentity>,
    },
    /// A run did not start.
    BlockFailed {
        /// The run.
        #[serde(flatten)]
        at: RunAt,
        /// Why.
        failed: StartFailed,
    },
    /// What saved options would run.
    StartReview {
        /// The request.
        request: u32,
        /// The answer.
        answer: Answered<Review, Refused>,
    },
    /// Something that already exists.
    BlockAnnounce {
        /// The registration.
        generation: CreatorGeneration,
        /// It.
        announce: Box<Announce>,
    },
    /// It takes an announced block back.
    BlockWithdraw {
        /// The run.
        #[serde(flatten)]
        at: RunAt,
        /// Why.
        why: Withdrawn,
    },
    /// It ties a block to others anew.
    BlockRebind {
        /// The run.
        #[serde(flatten)]
        at: RunAt,
        /// The block it now lives and dies with.
        #[serde(default)]
        bound_to: Option<BlockKey>,
        /// The block it can now be seen running in.
        #[serde(default)]
        runs_in: Option<BlockRef>,
    },
    /// A method's result.
    BlockResult {
        /// The request.
        request: u32,
        /// The result.
        answer: Answered<Bytes, CallFailed>,
    },
    /// The picture a viewer starts from.
    BlockCut {
        /// The request.
        request: u32,
        /// The picture.
        answer: Answered<Cut, ViewFailed>,
    },
    /// What a later run would need.
    BlockSaved {
        /// The request.
        request: u32,
        /// It, or nothing.
        answer: Answered<Option<Bytes>, Refused>,
    },
    /// What became of an answer.
    AnswerTaken {
        /// The run that asked.
        #[serde(flatten)]
        at: RunAt,
        /// The question.
        ask: AskId,
        /// The answer.
        operation: OperationId,
        /// What became of it.
        verdict: AnswerVerdict,
    },
    /// It does not know that message.
    Unsupported {
        /// Its type.
        what: String,
        /// The request in it, if there was one.
        #[serde(default)]
        request: Option<u32>,
    },
}

/// [`Opaque`] inside a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Bytes(#[serde(with = "super::text::opaque")] pub Opaque);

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

/// Fields that name a way in or an identity.
const FORBIDDEN: [&str; 6] = [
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
    "block_start",
    "review_start",
    "block_announced",
    "block_input",
    "block_resize",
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
        if let Some(name) = forbidden(&value) {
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
fn forbidden(value: &Value) -> Option<String> {
    match value {
        Value::Object(fields) => fields.iter().find_map(|(name, member)| {
            let bad = FORBIDDEN.contains(&name.as_str());
            bad.then(|| name.clone()).or_else(|| forbidden(member))
        }),
        Value::Array(members) => members.iter().find_map(forbidden),
        _ => None,
    }
}
