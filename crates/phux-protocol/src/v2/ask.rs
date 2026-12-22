//! Questions a block asks, and messages sent to one.

use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::keys::Stamp;
use super::names::AskId;
use super::open::{Extra, Kept, Open};
use super::value::open_byte;

/// The method that tells a block something, and the format of its
/// arguments, a [`Tell`] as JSON.
pub const TELL: &str = "phux.tell/1";

/// The format of its result, a [`TellResult`] as JSON.
pub const TOLD: &str = "phux.told/1";

/// An open question. It belongs to the block's creator; phux shows it,
/// checks who answers and carries one answer back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Ask {
    /// Names it within its run.
    pub id: AskId,
    /// Rises if the question changes. An answer names the one it answers.
    pub revision: u64,
    /// The question.
    pub title: String,
    /// More about it.
    pub body: Option<String>,
    /// How to answer. A form nobody here knows is shown as its title and
    /// body, with [`Self::open_in`].
    pub form: Open<AskForm>,
    /// Where to answer when that can't be done here: a URL.
    pub open_in: Option<String>,
    /// Whether an answer sent through phux is taken at all.
    pub answerable: bool,
    /// Who may answer. Left out, or not known to this build, only a person.
    #[serde(default)]
    pub answer_by: Open<AnswerBy>,
    /// When it stops waiting.
    pub until: Option<Stamp>,
    /// Whether the agent itself said this. Otherwise it was read off a
    /// screen.
    pub exact: bool,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// How a question is answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AskForm {
    /// Yes or no.
    Confirm,
    /// Pick from a list.
    Choice {
        /// The choices.
        options: Vec<Kept<AskOption>>,
        /// Whether more than one may be picked.
        many: bool,
        /// Whether other text may be given instead.
        custom: bool,
    },
    /// Write something.
    Text {
        /// Whether it may have several lines.
        multiline: bool,
    },
    /// Several questions at once.
    Several {
        /// The questions.
        items: Vec<Kept<AskItem>>,
    },
    /// Fill in fields.
    Fields {
        /// Their JSON Schema, as text.
        schema: String,
    },
}

/// One choice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AskOption {
    /// What an answer names.
    pub id: String,
    /// What a person reads.
    pub label: String,
    /// More about it.
    pub note: Option<String>,
}

/// One question of several.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AskItem {
    /// What an answer names.
    pub id: String,
    /// The question.
    pub title: String,
    /// How to answer it.
    pub form: Open<AskForm>,
}

/// Who may answer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AnswerBy {
    /// Only a person.
    #[default]
    Person,
    /// Anyone with permission, agents included.
    Anyone,
}

/// An answer, in the shape its [`AskForm`] asks for. An answer to a form
/// this build does not know is carried as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    /// To [`AskForm::Confirm`].
    Confirm(bool),
    /// To [`AskForm::Choice`].
    Choice {
        /// The ids chosen.
        chosen: BTreeSet<String>,
        /// Other text given instead.
        custom: Option<String>,
    },
    /// To [`AskForm::Text`].
    Text(String),
    /// To [`AskForm::Several`]: one for each, by its id.
    Several(BTreeMap<String, Open<Self>>),
    /// To [`AskForm::Fields`]: an object, which only the creator checks.
    Fields(serde_json::Value),
}

open_byte! {
    /// What became of an answer.
    pub enum Verdict {
        /// It was taken. The question is withdrawn everywhere.
        Taken = 1,
        /// The creator refused it, and says why.
        Refused = 2,
        /// Someone else answered first, or the question changed.
        TooLate = 3,
        /// Nobody can say. It is never sent again.
        Unknown = 4,
    }
}

/// A message to a block, as the arguments of [`TELL`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Tell {
    /// At most 64 KiB.
    pub text: String,
    /// What to do if it is busy. Who sent it is beside the call.
    #[serde(default)]
    pub when_busy: Open<WhenBusy>,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// What to do with a message to something busy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WhenBusy {
    /// Hold it until it is free.
    #[default]
    Queue,
    /// Give it now, to change what it is doing.
    Steer,
    /// Refuse it.
    Refuse,
}

/// What became of a message. Queued is not delivered, and delivered is not
/// understood.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TellResult {
    /// It has it.
    Accepted,
    /// It will get it.
    Queued,
    /// phux typed it at the prompt of an agent that has no other way in.
    Typed,
    /// It was not taken.
    Refused {
        /// Why.
        why: String,
    },
    /// Nobody can say. It is never sent again by another way.
    Unknown,
}
