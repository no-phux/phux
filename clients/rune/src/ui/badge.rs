//! Status marks and tone badges (OWN): colour, word and mark
//! together. Not a live region, so rows in long lists stay quiet; kit
//! `Badge` cannot take a tone.

use crate::ui::tokens::{Paint, Voice};
use phux_design::State;
use rune::{Color, El, row, text};

use super::tokens::Tokens;

/// `state`'s vector mark at `size`, named by its word for a screen reader
/// where the word itself is hidden.
pub(crate) fn mark(t: &Tokens, state: State, size: f32) -> El {
    let ink = t.status.state(state);
    let icon = rune::icon(ink.icon, size).color(ink.tone.ink);
    match ink.word {
        Some(word) => icon.label(word),
        None => icon.a11y_hidden(),
    }
}

/// A compact pill: `state`'s mark and `words` (its word when `None`) on
/// the tone's wash and edge. Takes a min-width only, so a translated word
/// never truncates.
pub(crate) fn tone_badge(t: &Tokens, state: State, words: Option<String>) -> El {
    let ink = t.status.state(state);
    let words = words.or_else(|| ink.word.map(str::to_owned));
    let font = if ink.bold {
        t.ty.caption.semibold()
    } else {
        t.ty.caption
    };
    pill(t, ink.tone.wash, ink.tone.edge)
        .child(
            rune::icon(ink.icon, t.icon.size.xs)
                .color(ink.tone.ink)
                .a11y_hidden(),
        )
        .children(words.map(|w| text(w).font(font).color(ink.tone.ink)))
}

/// The same pill for a word that is not a status (Recommended): no mark and
/// no wash, `text.dim` on the control edge, so it carries no tone.
pub(crate) fn neutral_badge(t: &Tokens, words: impl Into<String>) -> El {
    pill(t, Color::TRANSPARENT, t.roles.border.control.paint())
        .child(
            text(words.into())
                .font(t.ty.caption)
                .color(t.roles.text.dim.paint()),
        )
        .self_center()
}

fn pill(t: &Tokens, wash: Color, edge: Color) -> El {
    row()
        .gap(t.space.s1)
        .px(t.space.s1)
        .min_h(t.icon.size.lg)
        .items_center()
        .radius(t.radius.xs)
        .fill(wash)
        .border(t.space.hairline, edge)
}
