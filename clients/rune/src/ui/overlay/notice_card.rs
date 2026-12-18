//! The one card every notification is made of: a toast, a pane's
//! question and an update all float on the same liquid glass, at the same
//! width, corners, padding and type, so the stack they share reads as one
//! family. A phone's card is the same shape drawn opaque.

use rune::{El, col, row, text};

use super::{EXTENTS, Glass};
use crate::ui::controls::{Edging, Ground, Surface};
use crate::ui::tokens::{Paint, Tier, Tokens, Voice};

/// `card` dressed as a notification: the toast's glass on the floating
/// tier, the large radius and the sheen. On a phone the ground is opaque
/// with a hairline edge, an error's in its failed edge beside its mark.
pub(crate) fn dress(card: El, phone: bool, alert: bool, t: &Tokens) -> El {
    let overlay = t.roles.layer.overlay;
    let surface = Surface::new(Tier::Floating)
        .radius(t.radius.lg)
        .ground(Ground::glass(Glass::Toast, overlay, phone));
    let card = card.continuous_corners();
    if !phone {
        return surface.edge(Edging::Sheen).dress(card, t);
    }
    let edge = if alert {
        t.roles.status.failed_edge
    } else {
        t.roles.border.base
    };
    surface
        .edge(Edging::Shadow)
        .dress(card.border(t.space.hairline, edge.paint()), t)
}

/// A card's column, as wide as every other member of the stack: inset
/// like a toast, a little tighter on the trailing side where its close
/// button brings its own room.
pub(crate) fn column(key: impl Into<String>, t: &Tokens) -> El {
    let s = &t.space;
    col()
        .key(key.into())
        .w_full()
        .max_w(EXTENTS.toast_w)
        .min_h(s.row_h + s.s2)
        .pl(s.s3)
        .pr(s.s1)
        .py(s.s2)
        .gap(s.s1)
}

/// A line of the body, held off the trailing edge as far as the leading
/// one, since only the header's close sits in the tighter inset.
pub(crate) fn body(line: El, t: &Tokens) -> El {
    line.pr(t.space.s2)
}

/// The card's first line: what leads it (a mark or a machine's dot), its
/// title, then whatever trails (a hint, a spinner, its close).
pub(crate) fn header(
    lead: impl IntoIterator<Item = El>,
    title: El,
    trail: impl IntoIterator<Item = El>,
    t: &Tokens,
) -> El {
    let s = &t.space;
    row()
        .w_full()
        .min_h(s.row_h)
        .gap(s.s2)
        .items_center()
        .children(lead)
        .child(title.grow(1.0).min_w(0.0))
        .children(trail)
}

/// A card's title: the label role, semibold, one line.
pub(crate) fn title(words: impl Into<String>, t: &Tokens) -> El {
    text(words.into())
        .font(t.ty.label.semibold())
        .color(t.roles.text.text.paint())
        .truncate()
}

/// Quiet words under or beside a title: a caption in the dim ink.
pub(crate) fn detail(words: impl Into<String>, t: &Tokens) -> El {
    text(words.into())
        .font(t.ty.caption)
        .color(t.roles.text.dim.paint())
}

/// A card's actions, trailing, in one wrapping row.
pub(crate) fn actions(buttons: impl IntoIterator<Item = El>, t: &Tokens) -> El {
    row()
        .w_full()
        .gap(t.space.s2)
        .flex_wrap()
        .justify_end()
        .children(buttons)
}
