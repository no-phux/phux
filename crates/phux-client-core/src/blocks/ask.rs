//! Questions a block asks, and answers to them.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use phux_core::Stamp;
use phux_core::block::{BlockKey, Open};
use serde::{Deserialize, Serialize};
use thiserror::Error;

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
    /// Whether the page in [`Ask::open_in`] may be opened here. Show the whole
    /// address, and open it only after the server took the yes. `localhost` in
    /// it is the machine of whoever asks.
    OpenLink,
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

/// An answer to one question, made by [`Ask::answer`] and sent with
/// [`super::Port::answer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskAnswer {
    /// The block that asks.
    pub block: BlockKey,
    /// The question.
    pub ask: String,
    /// The revision of it that was answered.
    pub revision: u64,
    /// The answer.
    pub reply: AskReply,
}

/// What an answer says. The JSON is what the server takes. It is not
/// printed: it may be a password.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskReply {
    /// To [`AskForm::Confirm`] and [`AskForm::OpenLink`].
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
    Several(BTreeMap<String, Self>),
    /// To [`AskForm::Fields`]. Only the creator checks it.
    Fields(serde_json::Value),
}

impl fmt::Debug for AskReply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AskReply(..)")
    }
}

/// A reply that does not answer the question asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("that does not answer the question")]
pub struct NotAnAnswer;

impl Ask {
    /// Answer it for `block`, which asks it.
    ///
    /// # Errors
    ///
    /// [`NotAnAnswer`] when `reply` does not fit the form, or no answer is
    /// taken here. Who may answer is up to the server.
    pub fn answer(&self, block: BlockKey, reply: AskReply) -> Result<AskAnswer, NotAnAnswer> {
        let fits = self.form.known().is_some_and(|form| form.fits(&reply));
        if !self.answerable || !fits {
            return Err(NotAnAnswer);
        }
        Ok(AskAnswer {
            block,
            ask: self.id.clone(),
            revision: self.revision,
            reply,
        })
    }
}

impl AskForm {
    fn fits(&self, reply: &AskReply) -> bool {
        match (self, reply) {
            (Self::Confirm | Self::OpenLink, AskReply::Confirm(_)) => true,
            (Self::Text { multiline }, AskReply::Text(text)) => *multiline || !text.contains('\n'),
            (Self::Fields { .. }, AskReply::Fields(fields)) => fields.is_object(),
            (
                Self::Choice {
                    options,
                    many,
                    custom: takes_text,
                },
                AskReply::Choice { chosen, custom },
            ) => {
                let known = |id: &String| options.iter().any(|option| option.id == *id);
                let said = chosen.len() + usize::from(custom.is_some());
                let enough = if *many { said > 0 } else { said == 1 };
                enough && chosen.iter().all(known) && (*takes_text || custom.is_none())
            }
            (Self::Several { items }, AskReply::Several(replies)) => {
                let answered = |item: &AskItem| {
                    let (form, reply) = (item.form.known(), replies.get(&item.id));
                    form.zip(reply)
                        .is_some_and(|(form, reply)| form.fits(reply))
                };
                items.len() == replies.len() && items.iter().all(answered)
            }
            _ => false,
        }
    }
}
