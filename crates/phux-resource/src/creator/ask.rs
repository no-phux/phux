//! Questions a creator asks and the one answer each gets.
//!
//! The creator owns the question. Core shows it, checks who may answer and
//! carries one answer back; it never decides.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use phux_core::block::{Attribution, Open};
use phux_core::{OperationId, Stamp};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::tag::AskId;
use super::values::Refused;

/// Most bytes in a whole question, and in a whole reply, written as text.
pub const MAX_ASK_BYTES: usize = 64 * 1024;

/// One question. Only a block of a flavor that converses or can be typed into
/// may ask ([`super::Flavor::may_ask`]). Unique in its run by `id`; asking
/// again with the same id and a higher revision changes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    /// Its id.
    pub id: AskId,
    /// Rises when the question changes, so an answer to the old one is not
    /// taken for the new.
    pub revision: u64,
    /// The question in one line.
    pub title: String,
    /// More about it.
    #[serde(default)]
    pub body: Option<String>,
    /// What an answer looks like.
    pub form: Open<AskForm>,
    /// A web page where it can be answered instead. For [`AskForm::OpenLink`],
    /// the page to open.
    #[serde(default)]
    pub open_in: Option<WebLink>,
    /// Whether it can be answered here at all.
    #[serde(default)]
    pub answerable: bool,
    /// Who may answer.
    #[serde(default)]
    pub answer_by: AnswerBy,
    /// When it stops being asked. Core takes no answer after this and shows
    /// the question no more; the creator still judges one that was on its way.
    #[serde(default)]
    pub until: Option<Stamp>,
    /// Whether the creator knows this from its own source, rather than
    /// having read it off a screen.
    #[serde(default)]
    pub exact: bool,
}

/// Who may answer. A missing or unknown word means [`Self::Person`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerBy {
    /// Anyone with permission.
    Anyone,
    /// Only a person core has evidence of.
    #[default]
    #[serde(other)]
    Person,
}

/// What an answer looks like.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskForm {
    /// Yes or no.
    Confirm,
    /// One or more of these.
    Choice {
        /// The choices.
        options: Vec<AskOption>,
        /// Whether more than one may be chosen.
        many: bool,
        /// Whether the answer may be in its own words instead.
        custom: bool,
    },
    /// Words.
    Text {
        /// Whether more than one line is welcome.
        multiline: bool,
    },
    /// Several questions answered together. None of them is a `Several`.
    Several {
        /// They.
        items: Vec<AskItem>,
    },
    /// Fields described by a JSON Schema.
    Fields {
        /// The schema's text.
        schema: String,
    },
    /// May the page in [`Ask::open_in`] be opened on the person's own machine?
    /// A yes says that they agreed. Not one of `Several`.
    OpenLink,
}

/// One choice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskOption {
    /// What an answer says to choose it.
    pub id: String,
    /// What a person reads.
    pub label: String,
    /// More about it.
    #[serde(default)]
    pub note: Option<String>,
}

/// One question of several.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskItem {
    /// What an answer calls it.
    pub id: String,
    /// The question.
    pub title: String,
    /// What its answer looks like.
    pub form: Open<AskForm>,
}

/// An `http` or `https` address. Clients open it when a person asks, so no
/// other kind of address fits in one.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct WebLink(Box<str>);

impl WebLink {
    /// Check `text` and wrap it.
    ///
    /// # Errors
    ///
    /// [`Refused`] when it is not a web address of at most 2048 bytes.
    pub fn new(text: impl Into<Box<str>>) -> Result<Self, Refused> {
        let text = text.into();
        let rest = ["https://", "http://"]
            .iter()
            .find_map(|s| text.strip_prefix(s));
        let plain = text.len() <= 2048 && text.bytes().all(|b| b.is_ascii_graphic());
        if plain && rest.is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/')) {
            return Ok(Self(text));
        }
        Err(Refused::new("not a web address"))
    }

    /// The address.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for WebLink {
    type Error = Refused;

    fn try_from(text: String) -> Result<Self, Refused> {
        Self::new(text)
    }
}

impl From<WebLink> for String {
    fn from(link: WebLink) -> Self {
        link.0.into()
    }
}

/// An answer to one revision of a question. Printing one never shows what it
/// says.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    /// The question.
    pub ask: AskId,
    /// The revision that was shown.
    pub revision: u64,
    /// Names this answer: a repeat gets the first verdict.
    pub operation: OperationId,
    /// Who answers, filled in by core.
    pub by: Attribution,
    /// What they say.
    pub reply: Open<Reply>,
}

impl fmt::Debug for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Answer")
            .field("ask", &self.ask)
            .field("revision", &self.revision)
            .field("operation", &self.operation)
            .field("by", &self.by)
            .finish_non_exhaustive()
    }
}

/// What an answer says, in the shape its [`AskForm`] asks for. Printing one
/// shows its shape and nothing a person wrote.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    /// To [`AskForm::Confirm`] and [`AskForm::OpenLink`].
    Confirm(bool),
    /// To [`AskForm::Choice`].
    Choice {
        /// The ids chosen.
        chosen: BTreeSet<String>,
        /// Their own words.
        #[serde(default)]
        custom: Option<String>,
    },
    /// To [`AskForm::Text`].
    Text(String),
    /// To [`AskForm::Several`]: one reply for each item, by its id. None of
    /// them is a `Several`.
    Several(BTreeMap<String, Open<Self>>),
    /// To [`AskForm::Fields`]: an object. The creator checks it against its
    /// schema; core does not.
    Fields(Value),
}

impl fmt::Debug for Reply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Confirm(_) => "Confirm(..)",
            Self::Choice { .. } => "Choice(..)",
            Self::Text(_) => "Text(..)",
            Self::Several(_) => "Several(..)",
            Self::Fields(_) => "Fields(..)",
        })
    }
}

/// What became of an answer. The creator decides, and the first one it takes
/// wins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerVerdict {
    /// It was taken. The question is withdrawn everywhere.
    Taken,
    /// It was not, and the question is still open.
    Refused {
        /// Why.
        why: String,
    },
    /// The question was answered or withdrawn first.
    TooLate,
    /// Nobody can say. It is never sent again.
    Unknown,
}

impl Ask {
    /// Why core would refuse to show this question.
    ///
    /// # Errors
    ///
    /// [`Refused`] for one that is too large or can't be answered as asked.
    pub fn check(&self) -> Result<(), Refused> {
        let size = serde_json::to_vec(self).map_or(usize::MAX, |json| json.len());
        if size > MAX_ASK_BYTES {
            return Err(Refused::new(format!("over {MAX_ASK_BYTES} bytes")));
        }
        if self.title.trim().is_empty() {
            return Err(Refused::new("asks nothing"));
        }
        if self.form.known() == Some(&AskForm::OpenLink) && self.open_in.is_none() {
            return Err(Refused::new("names no page to open"));
        }
        self.form.known().map_or(Ok(()), |form| form.check(false))
    }

    /// Why core would not pass `answer` on at `now`. Who may answer is core's to
    /// check before this.
    ///
    /// # Errors
    ///
    /// [`Refused`] when it is too late, or answers another question, another
    /// revision or another form.
    pub fn accepts(&self, answer: &Answer, now: Stamp) -> Result<(), Refused> {
        let Self { id, revision, .. } = self;
        if (&answer.ask, &answer.revision) != (id, revision) {
            return Err(Refused::new("the question has changed"));
        }
        if self.until.is_some_and(|until| now > until) {
            return Err(Refused::new("the question is no longer asked"));
        }
        if !self.answerable {
            return Err(Refused::new("it can't be answered here"));
        }
        let size = serde_json::to_vec(&answer.reply).map_or(usize::MAX, |json| json.len());
        if size > MAX_ASK_BYTES {
            return Err(Refused::new(format!("over {MAX_ASK_BYTES} bytes")));
        }
        fits(&self.form, &answer.reply)
    }
}

/// A form this build doesn't know takes any reply: only its creator can say.
fn fits(form: &Open<AskForm>, reply: &Open<Reply>) -> Result<(), Refused> {
    let Some(form) = form.known() else {
        return Ok(());
    };
    match reply {
        Open::Known(reply) if form.takes(reply) => Ok(()),
        _ => Err(Refused::new("the answer does not fit the question")),
    }
}

impl AskForm {
    fn check(&self, inside: bool) -> Result<(), Refused> {
        match self {
            Self::Choice {
                options, custom, ..
            } => {
                let ids: BTreeSet<_> = options.iter().map(|option| &option.id).collect();
                if ids.len() != options.len() {
                    return Err(Refused::new("offers a choice twice"));
                }
                if options.is_empty() && !custom {
                    return Err(Refused::new("offers no choice"));
                }
                Ok(())
            }
            Self::Several { .. } if inside => Err(Refused::new("nests several questions")),
            Self::OpenLink if inside => Err(Refused::new("opens a page among several questions")),
            Self::Several { items } => {
                let ids: BTreeSet<_> = items.iter().map(|item| &item.id).collect();
                if items.is_empty() || ids.len() != items.len() {
                    return Err(Refused::new("asks an item twice, or none"));
                }
                let mut forms = items.iter().filter_map(|item| item.form.known());
                forms.try_for_each(|form| form.check(true))
            }
            Self::Fields { schema } => serde_json::from_str::<Value>(schema)
                .map(|_| ())
                .map_err(|_| Refused::new("has a schema that is not JSON")),
            Self::Confirm | Self::Text { .. } | Self::OpenLink => Ok(()),
        }
    }

    fn takes(&self, reply: &Reply) -> bool {
        match (self, reply) {
            (Self::Confirm | Self::OpenLink, Reply::Confirm(_))
            | (Self::Text { .. }, Reply::Text(_)) => true,
            (
                Self::Choice {
                    options,
                    many,
                    custom,
                },
                Reply::Choice {
                    chosen,
                    custom: words,
                },
            ) => {
                let offered = |id: &String| options.iter().any(|option| option.id == *id);
                let answers = chosen.len() + usize::from(words.is_some());
                chosen.iter().all(offered)
                    && (*custom || words.is_none())
                    && answers > 0
                    && (*many || answers == 1)
            }
            (Self::Several { items }, Reply::Several(replies)) => {
                let answered = |item: &AskItem| {
                    let reply = replies.get(&item.id);
                    let nests =
                        |reply: &Open<Reply>| matches!(reply.known(), Some(Reply::Several(_)));
                    reply.is_some_and(|reply| !nests(reply) && fits(&item.form, reply).is_ok())
                };
                replies.len() == items.len() && items.iter().all(answered)
            }
            (Self::Fields { .. }, Reply::Fields(fields)) => fields.is_object(),
            _ => false,
        }
    }
}
