//! A pane's card: its ground, rounded corners and rim, and how it comes,
//! goes and moves as the split tree changes.

use phux_protocol::ids::ResourceId;
use rune::{Color, El, el};

use super::super::tokens::Tier;
use super::{Paint, Tokens};
use crate::desk::Desk;
use crate::ui::Cover;

fn card_base(content: El, ground: Color, r: f32) -> El {
    el().w_full()
        .h_full()
        .radius(r)
        .continuous_corners()
        .fill(ground)
        .child(content.radius(r).continuous_corners().clip_rounded(r))
}

/// Draw over the content without affecting layout or pointer hits.
pub(super) fn rim(r: f32) -> El {
    el().cover().radius(r).continuous_corners().inert()
}

/// Keep the phone document frame used by the spatial canvas.
pub(super) fn phone_document_card(content: El, t: &Tokens) -> El {
    let r = t.radius.lg;
    let b = &t.roles.border;
    let base = card_base(content, t.roles.layer.ground.paint(), r);
    t.elevate(base, Tier::Raised).child(rim(r).border_gradient(
        t.space.hairline,
        b.base.paint(),
        b.muted.paint(),
    ))
}

/// Keep the pane keyed by its resource as the tree changes. On the
/// desktop a pane the tree moves (a split beside it, a neighbour closed,
/// zoom) mounts under a new path, so it flies from where it was drawn to
/// its new place on the stage's spring, its content kept at
/// its own size and cropped to the moving card rather than stretched. One
/// that is new grows in, and one that closes shrinks and fades as its
/// neighbours take its room.
pub(super) fn keyed(desk: &Desk, id: &ResourceId, card: El, t: &Tokens) -> El {
    let key = crate::ui::element_keys::pane_card(id);
    let card = super::name::named(desk, id, card, t);
    card.key(key).transition(crate::ui::motion::grow(t))
}
