//! What a program says to a person or of itself, written as JSON.

use serde::{Deserialize, Serialize};

use crate::v2::Open;

/// How a command of a shell ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ended {
    /// What it returned, if the shell says that.
    pub exit_code: Option<i32>,
}

/// The commands of a terminal's shell that are over. Who was away finds out
/// from it that one ended meanwhile, which the event says only once.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commands {
    /// How many, since the program started.
    pub over: u64,
    /// What the last one returned.
    #[serde(flatten)]
    pub last: Ended,
}

/// What a program wants a person to be told: plain text, one line each.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notify {
    /// At most 120 characters, and never none.
    pub title: String,
    /// At most 480 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// How much it matters. A terminal's own sequences do not say, and then it
    /// is told as a [`NoteLevel::Warn`] is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<Open<NoteLevel>>,
}

/// How much a [`Notify`] matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteLevel {
    /// Worth knowing: only for who looks at the window.
    Info,
    /// Something to look at, so whoever is elsewhere is told as well.
    Warn,
    /// Something went wrong, told likewise.
    Error,
}

/// What [`ASK`](super::ASK) is asked. The text is cleaned as a title question
/// is: one plain line, and at most 16 suggestions that can be typed as one line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    /// Names it within the run. 1 to 128 bytes, and no control character.
    /// Asking again under this id while it is open replaces that question.
    pub id: String,
    /// The question.
    pub question: String,
    /// Suggested answers, in the order they are offered.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suggestions: Vec<String>,
}
