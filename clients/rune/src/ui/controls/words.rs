//! The chrome's standing words: headings in one hierarchy, what an empty
//! place says, and the line under a field that failed.

use phux_design::Tone;
use rune::{Align, El, TextStyle, col, el, text};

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
/// form's type roles: a phone's are its own. The one builder for every
/// empty place; a phone ([`Tokens::touch`]) sets its symbol on a disc and
/// its title a size up.
pub(crate) fn empty_state(
    icon: Option<&'static rune::Icon>,
    title: impl Into<String>,
    detail: Option<String>,
    ty: &Type,
    t: &Tokens,
) -> El {
    let symbol = icon.map(|icon| {
        let mark = rune::icon(icon, t.icon.size.xl)
            .color(t.roles.text.faint.paint())
            .a11y_hidden();
        if t.touch() { disc(mark, t) } else { mark }
    });
    marked_state(symbol, title, detail, ty, t).role("status")
}

/// A round tile holding a symbol: a quiet disc that reads as a shape in a
/// light theme too.
fn disc(mark: El, t: &Tokens) -> El {
    let side = t.space.s16;
    el().size(side, side)
        .radius(t.radius.full)
        .center()
        .fill(t.roles.layer.sidebar.paint())
        .border(t.space.hairline, t.roles.border.muted.paint())
        .child(mark)
        .a11y_hidden()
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
    let phone = t.touch();
    let measure = if phone {
        crate::ui::tokens::layout::STATUS.phone_measure
    } else {
        crate::ui::tokens::layout::OVERLAY.words_w
    };
    let centred = |words: String, font: TextStyle, ink: rune::Color| {
        text(words)
            .font(font)
            .color(ink)
            .align(Align::Center)
            .wrap()
            .w_full()
            .max_w(measure)
    };
    let heading_font = if phone { ty.title } else { ty.lead };
    col()
        .w_full()
        .px(s.s6)
        .py(if phone { s.s10 } else { s.s8 })
        .gap(s.s2)
        .items_center()
        .children(symbol)
        .child(centred(title.into(), heading_font.semibold(), r.text.text.paint()).role("heading"))
        .children(detail.map(|detail| centred(detail, ty.body, r.text.dim.paint())))
}

/// How loud a note is: a caption under a control, or a line of body copy
/// standing in its own right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Note {
    /// Small, dim and wrapping: a hint beneath what it explains.
    Caption,
    /// A form's body size, dim, wrapping at any width: a sentence a list
    /// or sheet says on its own.
    Body,
}

/// A line of dim explanatory text at `level`, in the form's type roles.
pub(crate) fn note(level: Note, words: impl Into<String>, t: &Tokens) -> El {
    let ty = form_type(t.touch(), t);
    let font = match level {
        Note::Caption => ty.caption,
        Note::Body => ty.body,
    };
    text(words.into())
        .font(font)
        .color(t.roles.text.dim.paint())
        .w_full()
        .wrap_anywhere()
}

/// An inline line of status in `tone`'s ink at caption size: what failed,
/// what is pending, what finished. A failure reads as an alert at once;
/// the other tones as a status.
pub(crate) fn status_line(tone: Tone, words: impl Into<String>, t: &Tokens) -> El {
    toned(tone, words, t.ty.caption, t)
}

/// What went wrong with what was just sent or typed: the invalid state's
/// message, [`status_line`]'s failed tone, in the caller's `font`.
pub(crate) fn error_line(words: impl Into<String>, font: TextStyle, t: &Tokens) -> El {
    toned(Tone::Failed, words, font, t)
}

fn toned(tone: Tone, words: impl Into<String>, font: TextStyle, t: &Tokens) -> El {
    let line = text(words.into())
        .font(font)
        .color(t.status.tone(tone).ink)
        .wrap();
    line.role(if tone == Tone::Failed {
        "alert"
    } else {
        "status"
    })
}
