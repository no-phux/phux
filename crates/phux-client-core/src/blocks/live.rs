//! What is true of a block now and is stored nowhere: its status, its open
//! questions, who sizes it and who may type into it.
//!
//! The JSON of each is what the server sends, so an adapter can read them
//! straight from it. A choice this build does not know is kept as [`Open`];
//! a field it does not know is dropped, because a client never sends any of
//! this back.

use phux_core::Stamp;
use phux_core::block::{Attribution, Open};
use serde::{Deserialize, Serialize};

/// All of it, for one block. The default is what a new block starts with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Live {
    /// Why it can't be used now, if it can't.
    pub down: Option<Down>,
    /// What its creator last said about it.
    pub status: Option<Status>,
    /// Who sizes it. Absent when it has no size.
    pub size: Option<SizeOwner>,
    /// Who alone may type into it.
    pub lease: Option<InputLease>,
    /// Its open questions, in the order they were asked.
    pub asks: Vec<Ask>,
}

impl Live {
    /// Whether it waits for a person: it says so, or a question is open.
    #[must_use]
    pub fn needs_you(&self) -> bool {
        let says = self.status.as_ref().map(|status| &status.activity);
        !self.asks.is_empty() || says == Some(&Open::Known(Activity::NeedsYou))
    }
}

/// Why a block can't be used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Down {
    /// Why.
    pub why: Open<DownWhy>,
    /// What to tell a person, such as which program to open.
    pub note: Option<String>,
    /// When it is tried again.
    pub again: Option<Stamp>,
}

/// Why something is down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownWhy {
    /// Nothing by that creator's name is known there.
    NotInstalled,
    /// Its creator is not connected.
    CreatorAway,
    /// Its creator fell too far behind.
    Overloaded,
    /// Its host can't be reached.
    HostUnreachable,
}

/// The small common set every list can show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// What it calls itself now.
    pub title: Option<String>,
    /// What it is doing.
    #[serde(default = "unknown")]
    pub activity: Open<Activity>,
    /// The directory it is in.
    pub directory: Option<String>,
    /// How far along it is.
    pub progress: Option<Progress>,
    /// One plain line.
    pub note: Option<String>,
}

const fn unknown() -> Open<Activity> {
    Open::Known(Activity::Unknown)
}

/// What a block is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    /// Nobody said.
    Unknown,
    /// Waiting for something to do.
    Idle,
    /// Working.
    Working,
    /// Waiting for a person.
    NeedsYou,
    /// Finished what it was asked.
    Done,
}

/// How far along something is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Progress {
    /// Steps done.
    pub done: u32,
    /// Steps in all, when known.
    pub total: Option<u32>,
}

/// How large a block is drawn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    /// Across.
    pub width: u32,
    /// Down.
    pub height: u32,
    /// In what.
    pub unit: Open<SizeUnit>,
    /// One cell's width and height in pixels, when known.
    pub cell: Option<(u16, u16)>,
}

/// What a size counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeUnit {
    /// It has no size.
    None,
    /// Character cells.
    Cells,
    /// Pixels.
    Pixels,
}

/// A connected client. The number is only good while it is connected.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ClientRef {
    /// Its number.
    pub id: u32,
    /// The name it gave.
    pub name: String,
}

/// Who decides how large a block is drawn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SizeOwner {
    /// The size now. Kept when nobody is left.
    pub size: Size,
    /// Whose size it is. Absent: nobody shows it.
    pub owner: Option<ClientRef>,
    /// Whether typing elsewhere leaves the owner in place.
    pub pinned: bool,
    /// Who is next, in order.
    pub waiting: Vec<ClientRef>,
}

/// The only client that may type into a block now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputLease {
    /// That client.
    pub holder: ClientRef,
    /// Who it types for.
    pub by: Attribution,
    /// When it lapses unless taken again.
    pub until: Option<Stamp>,
}

/// An open question. It belongs to the block that asks, whether or not that
/// block runs in a terminal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    /// Names it within the block.
    pub id: String,
    /// Rises if the question changes. An answer names the one it answers.
    pub revision: u64,
    /// The question.
    pub title: String,
    /// More about it.
    pub body: Option<String>,
    /// How to answer.
    pub form: Open<AskForm>,
    /// Where to answer when that can't be done here.
    pub open_in: Option<String>,
    /// Whether an answer sent through phux is taken at all.
    pub answerable: bool,
    /// Who may answer. Left out, or not known to this build, only a person.
    #[serde(default = "only_a_person")]
    pub answer_by: Open<AnswerBy>,
    /// When it stops waiting.
    pub until: Option<Stamp>,
    /// Whether the agent itself said this. Otherwise it was read off a
    /// screen.
    pub exact: bool,
}

const fn only_a_person() -> Open<AnswerBy> {
    Open::Known(AnswerBy::Person)
}

impl Ask {
    /// Whether it can be answered from here, by a person or by an agent.
    /// When not, show its title and body, and [`Self::open_in`].
    #[must_use]
    pub fn takes_answer(&self, from_a_person: bool) -> bool {
        let form = self.form.known().is_some_and(AskForm::is_understood);
        let anyone = self.answer_by == Open::Known(AnswerBy::Anyone);
        self.answerable && form && (from_a_person || anyone)
    }
}

/// How a question is answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskForm {
    /// Yes or no.
    Confirm,
    /// Pick from a list.
    Choice {
        /// The choices.
        options: Vec<AskOption>,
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
        items: Vec<AskItem>,
    },
    /// Fill in fields.
    Fields {
        /// Their JSON Schema, as text.
        schema: String,
    },
}

impl AskForm {
    /// Whether every part of it is a form this build knows.
    fn is_understood(&self) -> bool {
        match self {
            Self::Several { items } => items.iter().all(|item| item.form.known().is_some()),
            _ => true,
        }
    }
}

/// One choice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskOption {
    /// What an answer names.
    pub id: String,
    /// What a person reads.
    pub label: String,
    /// More about it.
    pub note: Option<String>,
}

/// One question of several.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskItem {
    /// What an answer names.
    pub id: String,
    /// The question.
    pub title: String,
    /// How to answer it.
    pub form: Open<AskForm>,
}

/// Who may answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerBy {
    /// Only a person.
    Person,
    /// Anyone with permission, agents included.
    Anyone,
}
