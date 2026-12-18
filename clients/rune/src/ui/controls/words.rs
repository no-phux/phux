//! The chrome's standing words: headings in one hierarchy, what an empty
//! place says, and the line under a field that failed.

use rune::{Align, El, TextStyle, col, text};

use crate::ui::tokens::{Paint, Tokens, Type, Voice};

/// Where a heading sits in the one hierarchy. Each level is one look and
/// one accessibility level, so a reader hears the outline the eye sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Level {
    /// What a sheet or a page is: its name in its header (level 1).
    Title,
    /// What a card holds, on the card (level 2).
    Card,
    /// A named part of a sheet: Settings' categories, Machines' lists
    /// (level 2).
    Section,
    /// A group inside a section: Updates under About, Paired devices
    /// (level 3).
    Group,
}

impl Level {
    const fn aria(self) -> u32 {
        match self {
            Self::Title => 1,
            Self::Card | Self::Section => 2,
            Self::Group => 3,
        }
    }

    /// The level's type. A phone reads a size up, and its titles are every
    /// phone sheet's, capped as a bar's title is.
    pub(crate) fn font(self, phone: bool, t: &Tokens) -> TextStyle {
        match (self, phone) {
            (Self::Title | Self::Card, true) => crate::ui::phone::sheet::title_type(t),
            (Self::Title | Self::Card, false) => t.ty.lead.semibold(),
            (Self::Section | Self::Group, true) => t.ty.body.semibold(),
            (Self::Section | Self::Group, false) => t.ty.label.semibold(),
        }
    }

    /// Titles name what you're looking at, in the text ink; sections and
    /// groups step back to the dim ink so their rows lead.
    fn ink(self, t: &Tokens) -> rune::Color {
        match self {
            Self::Title | Self::Card => t.roles.text.text.paint(),
            Self::Section | Self::Group => t.roles.text.dim.paint(),
        }
    }
}

/// A heading at `level`: its type, ink and role from the one hierarchy.
pub(crate) fn heading(level: Level, words: impl Into<String>, phone: bool, t: &Tokens) -> El {
    text(words.into())
        .font(level.font(phone, t))
        .color(level.ink(t))
        .role("heading")
        .level(level.aria())
}

/// The type roles of a form: a phone's are its own, a size up.
pub(crate) const fn form_type(phone: bool, t: &Tokens) -> Type {
    if phone { t.phone } else { t.ty }
}

/// What stands where a list has nothing: an optional neutral symbol (no
/// status tone is spent when nothing needs you), what is missing, and
/// what would land here. Read as a status when it appears. `ty` is the
/// form's type roles: a phone's are its own.
pub(crate) fn empty_state(
    icon: Option<&'static rune::Icon>,
    title: impl Into<String>,
    detail: Option<String>,
    ty: &Type,
    t: &Tokens,
) -> El {
    let symbol = icon.map(|icon| {
        rune::icon(icon, t.icon.size.xl)
            .color(t.roles.text.faint.paint())
            .a11y_hidden()
    });
    marked_state(symbol, title, detail, ty, t).role("status")
}

/// [`empty_state`] under a symbol of the caller's: a failure's mark where
/// something stopped. Every empty, stopped and failed place is this one
/// face: a symbol, a short title, one sentence, then what to do about it.
pub(crate) fn marked_state(
    symbol: Option<El>,
    title: impl Into<String>,
    detail: Option<String>,
    ty: &Type,
    t: &Tokens,
) -> El {
    let s = &t.space;
    let r = &t.roles;
    let centred = |words: String, font: TextStyle, ink: rune::Color| {
        text(words)
            .font(font)
            .color(ink)
            .align(Align::Center)
            .wrap()
            .w_full()
            .max_w(crate::ui::tokens::layout::OVERLAY.words_w)
    };
    col()
        .w_full()
        .px(s.s6)
        .py(s.s8)
        .gap(s.s2)
        .items_center()
        .children(symbol)
        .child(centred(
            title.into(),
            ty.lead.semibold(),
            r.text.text.paint(),
        ))
        .children(detail.map(|detail| centred(detail, ty.body, r.text.dim.paint())))
}

/// What went wrong with what was just sent or typed: the invalid state's
/// message, in the failed tone at caption size, read at once.
pub(crate) fn error_line(words: impl Into<String>, font: TextStyle, t: &Tokens) -> El {
    text(words.into())
        .font(font)
        .color(t.roles.status.failed.paint())
        .wrap()
        .role("alert")
}
