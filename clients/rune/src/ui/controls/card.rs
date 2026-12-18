//! The one grouped card: an opaque raised face that holds a step's or a
//! panel's choices, in one of two sizes that each fix a radius and a
//! padding, so cards read as one family wherever they are built.

use rune::{El, col};

use crate::ui::tokens::{Paint, Tokens};

/// How much room a card makes for what it holds. `Normal` is a step's own
/// panel or tile; `Compact` is a small group beside other content (a dock,
/// a row). `Flush` is a `Normal` card whose rows pad themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CardSize {
    Compact,
    Normal,
    Flush,
}

/// An empty card of `size`: a column on `layer.raised`, with continuous
/// corners and no edge. The caller sets its width, gap and children.
pub(crate) fn card(size: CardSize, t: &Tokens) -> El {
    let s = &t.space;
    let (radius, pad) = match size {
        CardSize::Compact => (t.radius.md, s.s3),
        CardSize::Normal => (t.radius.lg, s.s4),
        CardSize::Flush => (t.radius.lg, 0.0),
    };
    col()
        .padding(pad)
        .radius(radius)
        .continuous_corners()
        .fill(t.roles.layer.raised.paint())
}

/// A card that can be pressed: `face` (built from [`card`]) under the
/// kit's hover and press washes. Chain its press onto what this returns.
pub(crate) fn pressable(face: El, t: &Tokens) -> El {
    t.kit.interactive(face)
}
