//! The one header of a panel: a title, the line that says more, and what
//! stands at the trailing edge. Every card, section and page that opens
//! with a name builds it here, so the app's headers share a type, a gap
//! and an outline level.

use rune::{El, col, row};

use super::words::{Level, Note, heading, note};
use crate::ui::tokens::Tokens;

/// How much a header names: fixes its type, the gap to its detail and its
/// heading level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HeaderSize {
    /// What a page or sheet is (level 1); on a phone, every sheet's title.
    Page,
    /// What a card or panel holds (level 2).
    Panel,
    /// A named group inside a panel, a size down and dim (level 3).
    Section,
}

impl HeaderSize {
    const fn level(self) -> Level {
        match self {
            Self::Page => Level::Title,
            Self::Panel => Level::Card,
            Self::Section => Level::Group,
        }
    }

    const fn gap(self, t: &Tokens) -> f32 {
        match self {
            Self::Page | Self::Panel => t.space.s1,
            Self::Section => t.space.s0_5,
        }
    }

    /// A section's detail is a caption (a body on a phone, as a form's
    /// secondary words are); the larger headers say it in body copy.
    fn detail(self, t: &Tokens) -> Note {
        match self {
            Self::Section if !t.touch() => Note::Caption,
            _ => Note::Body,
        }
    }
}

/// A header being built: [`Header::new`], then `detail` and `trailing`.
pub(crate) struct Header {
    size: HeaderSize,
    title: String,
    detail: Option<String>,
    trailing: Vec<El>,
}

impl Header {
    pub(crate) fn new(size: HeaderSize, title: impl Into<String>) -> Self {
        Self {
            size,
            title: title.into(),
            detail: None,
            trailing: Vec::new(),
        }
    }

    /// A dim line under the title.
    pub(crate) fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// What ends the header: a count, an action, a close.
    pub(crate) fn trailing(mut self, trailing: impl IntoIterator<Item = El>) -> Self {
        self.trailing.extend(trailing);
        self
    }

    /// The header. With no detail and nothing trailing it is the bare
    /// heading, so the caller can still key, wrap or truncate its title.
    pub(crate) fn build(self, t: &Tokens) -> El {
        let phone = t.touch();
        let title = heading(self.size.level(), self.title, phone, t);
        let titled = match self.detail {
            None if self.trailing.is_empty() => title,
            None => title.wrap_anywhere(),
            Some(detail) => col()
                .w_full()
                .gap(self.size.gap(t))
                .child(title.wrap_anywhere())
                .child(note(self.size.detail(t), detail, t)),
        };
        if self.trailing.is_empty() {
            return titled;
        }
        // At the accessibility sizes the title keeps its own line and what
        // trails it drops under, rather than squeezing either.
        if phone && t.large_text() {
            return col()
                .w_full()
                .gap(t.space.s1)
                .child(titled.w_full())
                .child(row().gap(t.space.s2).items_center().children(self.trailing));
        }
        row()
            .w_full()
            .gap(t.space.s2)
            .items_center()
            .child(titled.grow(1.0).min_w(0.0))
            .children(self.trailing)
    }
}
