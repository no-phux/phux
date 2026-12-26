//! A question of whoever runs in a terminal, and the answer to it.

use std::fmt;

use serde::{Deserialize, Serialize};

/// The method that asks a person a question, as a program does with its title.
/// It is asked an [`Asked`] as [`ASK_ARGS`]. Asking again under the same id
/// while that question is open replaces it.
///
/// It answers an [`AskRef`] as [`ANSWER_ARGS`], with the number the question
/// got. The answer to it is never typed: whoever asked reads it with
/// [`ANSWER`].
pub const ASK: &str = "ask";
/// How an [`Asked`] is written: JSON.
pub const ASK_ARGS: &str = "terminal.ask/1";
/// The method that says what became of a question of [`ASK`].
///
/// It is asked an [`AskRef`] and answers an [`AskState`], both as
/// [`ANSWER_ARGS`]. The last 16 that are over are kept in memory and through an
/// upgrade, and nowhere else.
pub const ANSWER: &str = "answer";
/// The method that takes a question back, because nobody waits for its answer.
///
/// It is asked an [`AskRef`] as [`ANSWER_ARGS`]. One that is over stays as it
/// is.
pub const UNASK: &str = "unask";
/// How an [`AskRef`] and an [`AskState`] are written: JSON.
pub const ANSWER_ARGS: &str = "terminal.answer/1";

/// What [`ASK`] is asked. The text is cleaned as a title question is: one
/// plain line, and at most 16 suggestions that can be typed as one line.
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
    /// The agent in the terminal asks by itself, as with a dialog, and reads
    /// the keyboard for the answer. So it is typed, for that very process
    /// alone. Refused when no agent has the terminal.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub for_program: bool,
}

/// Which question of [`ASK`] is meant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskRef {
    /// The name it was asked under.
    pub id: String,
    /// The number it got, since a name may be asked again. Without one it is
    /// the last question of that name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
}

/// What became of a question.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AskState {
    /// Nobody has answered yet.
    Open,
    /// Somebody has.
    Answered {
        /// One line of text. It may be a password.
        answer: String,
    },
    /// It was taken back, or another one was asked in its place.
    Withdrawn,
}

impl fmt::Debug for AskState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Open => "Open",
            Self::Answered { .. } => "Answered(..)",
            Self::Withdrawn => "Withdrawn",
        })
    }
}
