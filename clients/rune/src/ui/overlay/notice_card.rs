//! The one card every notification is made of: a toast, a pane's
//! question and an update all float on the same liquid glass, at the same
//! width, corners, padding and type, so the stack they share reads as one
//! family. A phone's card is the same shape drawn opaque. Every producer
//! fills in a [`Card`] and [`card`] lays it out the one way: the header
//! (what leads it, its title, what trails, its close always rightmost),
//! the body's lines, and the actions at the foot.

use rune::{El, Transition, col, row, text};

use super::{EXTENTS, Glass};
use crate::ui::controls::{Edging, Ground, Surface};
use crate::ui::tokens::{Paint, Tier, Tokens, Voice};

/// One notification, before it is laid out. Its close is required: every
/// card can be put away.
pub(crate) struct Card {
    /// The card's key, which its slot and its tests find it by.
    pub key: String,
    /// What leads the header: a mark, a machine's dot.
    pub lead: Vec<El>,
    /// The header's title, which takes the room the rest leave.
    pub title: El,
    /// What trails the title, before the close: a hint, a spinner.
    pub trail: Vec<El>,
    /// The close, rightmost in the header.
    pub close: El,
    /// The lines under the header.
    pub body: Vec<El>,
    /// The card's actions, in one trailing row at its foot; no row without.
    pub actions: Vec<El>,
}

impl Card {
    /// A card keyed `key` with only its title and its close.
    pub(crate) fn new(key: impl Into<String>, title: El, close: El) -> Self {
        Self {
            key: key.into(),
            lead: Vec::new(),
            title,
            trail: Vec::new(),
            close,
            body: Vec::new(),
            actions: Vec::new(),
        }
    }
}

/// `c` laid out and dressed: the header, the body's lines, then the
/// actions. Its slot moves it, so the card itself never transitions.
pub(crate) fn card(c: Card, phone: bool, alert: bool, t: &Tokens) -> El {
    let Card {
        key,
        lead,
        title,
        trail,
        close,
        body: lines,
        actions: buttons,
    } = c;
    let foot = (!buttons.is_empty()).then(|| body(actions(buttons, t), t));
    let column = column(key, t)
        .transition(Transition::none())
        .child(header(lead, title, trail.into_iter().chain([close]), t))
        .children(lines.into_iter().map(|line| body(line, t)))
        .children(foot);
    dress(column, phone, alert, t)
}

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
fn column(key: impl Into<String>, t: &Tokens) -> El {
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
fn body(line: El, t: &Tokens) -> El {
    line.pr(t.space.s2)
}

/// The card's first line: what leads it (a mark or a machine's dot), its
/// title, then whatever trails (a hint, a spinner) and its close.
fn header(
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
fn actions(buttons: impl IntoIterator<Item = El>, t: &Tokens) -> El {
    row()
        .w_full()
        .gap(t.space.s2)
        .flex_wrap()
        .justify_end()
        .children(buttons)
}
