//! The chip laid over a pane or its card: one raised pill with one radius,
//! so a pane number, a host, `sync`, a lock and a drop target read as one
//! family. Callers place it and key it; the chip dresses it.

use rune::{Color, El, Icon, TextStyle, el, row, text};

use crate::ui::tokens::{Paint, Tokens};

/// How much room a chip's content gets: a caption's line, or a big digit
/// or a sentence standing alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Room {
    Snug,
    Roomy,
}

/// The chip's frame around `content`: the raised fill, the one radius,
/// and a hairline in `edge` when it marks focus.
pub(crate) fn pane_chip(content: El, room: Room, edge: Option<Color>, t: &Tokens) -> El {
    let s = &t.space;
    let (x, y) = match room {
        Room::Snug => (s.s2, s.s1),
        Room::Roomy => (s.s4, s.s3),
    };
    let chip = el()
        .px(x)
        .py(y)
        .radius(t.radius.md)
        .fill(t.roles.layer.raised.paint());
    let chip = match edge {
        Some(edge) => chip.border(s.hairline, edge),
        None => chip,
    };
    let chip = if t.touch() {
        chip.continuous_corners()
    } else {
        chip
    };
    chip.child(content)
}

/// A caption-sized chip: `words` in `ink`, after an optional symbol.
pub(crate) fn pane_tag(
    icon: Option<&'static Icon>,
    words: impl Into<String>,
    font: TextStyle,
    ink: Color,
    t: &Tokens,
) -> El {
    let label = text(words.into())
        .font(font)
        .color(ink)
        .truncate()
        .min_w(0.0)
        .shrink();
    let symbol = icon.map(|icon| rune::icon(icon, t.icon.size.xs).color(ink).a11y_hidden());
    let content = row()
        .gap(t.space.icon_gap)
        .min_w(0.0)
        .items_center()
        .children(symbol)
        .child(label);
    pane_chip(content, Room::Snug, None, t)
}
