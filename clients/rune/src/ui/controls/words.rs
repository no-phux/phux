//! The chrome's standing words: headings in one hierarchy, what an empty
//! place says, and the line under a field that failed.

use phux_design::Tone;
use rune::{Align, El, TextStyle, col, el, text};

use crate::ui::tokens::{Paint, Tokens, Voice};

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

    /// The level's type. Its titles are every phone sheet's, capped as a bar's
    /// title is.
    pub(crate) fn font(self, t: &Tokens) -> TextStyle {
        match self {
            Self::Title | Self::Card => crate::ui::phone::sheet::title_type(t),
            Self::Section | Self::Group => t.ty.body.semibold(),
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
pub(crate) fn heading(level: Level, words: impl Into<String>, t: &Tokens) -> El {
    text(words.into())
        .font(level.font(t))
        .color(level.ink(t))
        .role("heading")
        .level(level.aria())
}

/// What stands where a list has nothing: an optional neutral symbol (no
/// status tone is spent when nothing needs you), what is missing, and
/// what would land here. Read as a status when it appears. The one builder for
/// every empty place.
pub(crate) fn empty_state(
    icon: Option<&'static rune::Icon>,
    title: impl Into<String>,
    detail: Option<String>,
    t: &Tokens,
) -> El {
    let ty = &t.phone;
    let symbol = icon.map(|icon| {
        let mark = rune::icon(icon, t.icon.size.xl)
            .color(t.roles.text.faint.paint())
            .a11y_hidden();
        disc(mark, t)
    });
    let s = &t.space;
    let r = &t.roles;
    let measure = crate::ui::tokens::layout::STATUS.phone_measure;
    let centred = |words: String, font: TextStyle, ink: rune::Color| {
        text(words)
            .font(font)
            .color(ink)
            .align(Align::Center)
            .wrap()
            .w_full()
            .max_w(measure)
    };
    col()
        .w_full()
        .px(s.s6)
        .py(s.s10)
        .gap(s.s2)
        .items_center()
        .children(symbol)
        .child(centred(title.into(), ty.title.semibold(), r.text.text.paint()).role("heading"))
        .children(detail.map(|detail| centred(detail, ty.body, r.text.dim.paint())))
        .role("status")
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
    let ty = t.phone;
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
