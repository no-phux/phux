//! The questions of `phux ask` that ended with the run they were asked in.
//!
//! Neither a question nor its answer is stored, since either may hold a secret.
//! Only its name is, so that the next run can say that it was lost: to the
//! person in the terminal, and to whoever asks what became of it.

use phux_protocol::v2::terminal::AskRef;
use phux_resource::creator::AskId;
use serde::{Deserialize, Serialize};

use super::{MOST_OVER, Question};

/// What is stored of one question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(in super::super) struct Name {
    pub(in super::super) id: String,
    pub(in super::super) revision: u64,
    /// Nobody has answered it yet, and nobody has taken it back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(in super::super) is_open: bool,
}

impl Name {
    pub(in super::super) fn is(&self, of: &AskRef) -> bool {
        self.id == of.id && of.revision.is_none_or(|of| of == self.revision)
    }
}

impl Question {
    /// For a program that starts where these were asked before.
    pub(in super::super) fn after(lost: Vec<Name>) -> Self {
        Self {
            lost,
            ..Self::default()
        }
    }

    /// Those of `phux ask` that the next run is to know, the newest last.
    pub(in super::super) fn names(&mut self) -> Vec<Name> {
        self.end_if_over();
        let name = |id: &AskId, revision, is_open| Name {
            id: id.as_str().to_owned(),
            revision,
            is_open,
        };
        let open = self.open.iter().filter(|_| self.is_waited_for());
        let mut names = self.lost.clone();
        names.extend(self.over.iter().map(|it| name(&it.id, it.revision, false)));
        names.extend(open.map(|ask| name(&ask.id, ask.revision, true)));
        names.drain(..names.len().saturating_sub(MOST_OVER));
        names
    }

    pub(in super::super) fn is_lost(&self, of: &AskRef) -> bool {
        self.lost.iter().any(|name| name.is(of))
    }
}

/// What the next run shows of the one that was open, above what it says itself.
pub(in super::super) fn line(names: &[Name]) -> Option<String> {
    let open = names.iter().rfind(|name| name.is_open)?;
    // The store is a file, and this is drawn.
    let id: String = open.id.chars().filter(|c| !c.is_control()).collect();
    Some(format!(
        "\x1b[2m-- `phux ask` had the question \"{id}\" open here. It ended with what ran here, \
         and nobody had answered it. --\x1b[0m\r\n"
    ))
}
