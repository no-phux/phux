//! A block that shows a text: a chat, a board, a folder, a report. Where
//! creators write to a reader, `docs/creator-documents.md` says what that is.

use std::sync::Arc;

use phux_client_core::blocks::{Own, SessionView};
use phux_client_core::shown::Text;
use phux_protocol::v2::{Attribution, Open, Party, PrincipalId};

use super::Server;
use super::pane::Pane;

pub(crate) mod goal;
pub(crate) mod read;
pub(crate) mod table;

use read::{Page, visible};

/// Markdown whose words are all the creator's own.
const OWN: &str = "text/markdown;by=creator";
const MARKDOWN: &str = "text/markdown";
/// What this phone can show, what it shows best first.
pub(super) const FORMATS: &[&str] = &[OWN, MARKDOWN, "text/plain", "text/html", "application/json"];
/// Most of a text that is shown as it is written. It is one run of letters,
/// which is laid out whole.
const MOST_PLAIN: usize = 128 << 10;
/// What there is to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Paper {
    Markdown(Arc<Page>),
    /// As it is written.
    Plain(String),
}

impl Paper {
    /// `you`: who reads it, as [`name_of`] has it.
    pub(super) fn read(text: &Text, you: Option<&str>) -> Self {
        let words = text.words();
        match text.format() {
            OWN => Self::Markdown(Arc::new(Page::own(&words, you))),
            MARKDOWN => Self::Markdown(Arc::new(Page::of_others(&words))),
            _ => Self::Plain(visible(begin_of(&words))),
        }
    }
}

/// The reader, as a link to a person names one.
pub(super) fn name_of(you: &Attribution) -> Option<String> {
    let Open::Known(Party::Principal(Open::Known(principal))) = &you.party else {
        return None;
    };
    match principal {
        PrincipalId::Owner => Some("owner".to_owned()),
        PrincipalId::Credential(id) => Some(format!("credential/{id}")),
        PrincipalId::System => None,
    }
}

fn begin_of(words: &str) -> &str {
    &words[..words.floor_char_boundary(MOST_PLAIN)]
}

impl Server {
    /// Whether the block on the screen can be told things.
    pub(crate) fn converses(&self) -> bool {
        let of = |view: &SessionView, own: &Own| {
            let block = view.block(own.focused(view)?)?;
            Some(block.facts.known.converses)
        };
        self.look(of).flatten().unwrap_or_default()
    }

    /// Whether a person writes to it on a line: it converses and has no keys,
    /// as a chat.
    pub(crate) fn has_line(&self) -> bool {
        self.pane.as_ref().is_some_and(Pane::is_told) && self.converses()
    }
}
