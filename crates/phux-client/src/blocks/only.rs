//! [`only_one`]: one block, or a list and nothing done.

use phux_protocol::v2::words::Phrase;
use phux_protocol::v2::{Kept, Match};
use schemars::JsonSchema;
use serde::Serialize;

/// Words that do not mean exactly one block now. Nothing was done.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.say())]
pub struct NotOne {
    /// What was said.
    pub said: Phrase,
    /// Every block it could mean. Empty: none.
    pub candidates: Vec<Candidate>,
}

/// A block that words could mean, to choose from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Candidate {
    /// Its key.
    pub id: String,
    /// Its short number on the host that was asked, for typing: `@7`.
    pub at: String,
    /// The key of the host it runs on.
    pub host: String,
    /// Its name.
    pub name: Option<String>,
    /// The key of its session.
    pub session: String,
    /// Who made it.
    pub creator: String,
    /// And as what.
    pub flavor: String,
}

/// The one block the server found for `said`.
///
/// `matches` is all of `RESOLVED`, every part of it: with one part missing,
/// two matches would look like one.
///
/// # Errors
///
/// [`NotOne`], with all of them, when there is none or more than one.
pub fn only_one<'a>(said: &Phrase, matches: &'a [Kept<Match>]) -> Result<&'a Match, NotOne> {
    if let [one] = matches {
        return Ok(one);
    }
    Err(NotOne {
        said: said.clone(),
        candidates: matches.iter().map(|found| Candidate::of(found)).collect(),
    })
}

impl Candidate {
    fn of(found: &Match) -> Self {
        Self {
            id: found.block.block.to_string(),
            at: format!("@{}", found.alias.0),
            host: found.block.host.to_string(),
            name: found.name.clone(),
            session: found.session.to_string(),
            creator: found.made_by.creator.to_string(),
            flavor: found.made_by.flavor.to_string(),
        }
    }
}

impl NotOne {
    /// A stable word for a program. A command that gets one exits with 2.
    #[must_use]
    pub const fn reason(&self) -> &'static str {
        if self.candidates.is_empty() {
            "target_not_found"
        } else {
            "ambiguous_target"
        }
    }

    fn say(&self) -> String {
        if self.candidates.is_empty() {
            let hint = self.said.target.hint();
            let hint = hint.map_or_else(String::new, |hint| format!("; {hint}"));
            return format!("`{}` names no block{hint}", self.said);
        }
        let all: Vec<_> = self.candidates.iter().map(Candidate::say).collect();
        let (said, count) = (&self.said, all.len());
        let all = all.join(", ");
        format!("`{said}` could mean {count} blocks: {all}; name one of them")
    }
}

impl Candidate {
    /// `@7 tests`, with nothing in it that could move a cursor.
    fn say(&self) -> String {
        let name = self.name.as_deref().unwrap_or(&self.flavor);
        format!("{} {}", self.at, name.replace(char::is_control, " "))
    }
}
