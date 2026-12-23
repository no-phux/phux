//! A pane's card: its ground, rounded corners and rim, and how it comes,
//! goes and moves as the split tree changes.

use phux_protocol::ids::ResourceId;
use rune::{Color, El, Transition, col, el};

use super::super::tokens::Tier;
use super::{Paint, Tokens};
use crate::desk::Desk;
use crate::ui::Cover;

/// The pane's frame. Focus changes only its edge; every grid stays at full strength.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum Lit {
    Resting,
    Focused,
    /// A lone pane in the folded, bare, or quick window: no rim or rounding.
    Flush,
}

impl Lit {
    pub(super) fn of(desk: &Desk, several: bool, focused: bool) -> Self {
        if !several && (desk.flush() || desk.bare_chromeless() || desk.quick.is_some()) {
            Self::Flush
        } else if several && focused {
            Self::Focused
        } else {
            Self::Resting
        }
    }

    pub(super) const fn radius(self, t: &Tokens) -> f32 {
        if matches!(self, Self::Flush) {
            0.0
        } else {
            t.radius.md
        }
    }
}

/// Paint focus with the control-contrast edge. Its extra width also
/// distinguishes it in forced colors, where both edges use system text.
/// The resting edge is keyed `rim` and the focused one `rim-focus` over
/// it, so a focus that moves crossfades the two on the stage's spring.
pub(in crate::ui) fn card(content: El, ground: Color, lit: Lit, t: &Tokens) -> El {
    rimmed(None, content, ground, lit, t)
}

/// [`card`] for the pane `id`, whose edge flies with it (see [`keyed`]),
/// lit for a moment when a program rings its bell where you can see it.
pub(super) fn pane_card(
    desk: &Desk,
    id: &ResourceId,
    content: El,
    ground: Color,
    lit: Lit,
    t: &Tokens,
) -> El {
    let card = rimmed(Some(id), content, ground, lit, t);
    if !desk.inbox.alerts.bell.lit(id) {
        return card;
    }
    card.child(
        rim(lit.radius(t))
            .key("rim-bell")
            .border(t.space.focus_ring.width, t.roles.status.needs_you.paint())
            .transition(crate::ui::motion::bell(t)),
    )
}

fn rimmed(id: Option<&ResourceId>, content: El, ground: Color, lit: Lit, t: &Tokens) -> El {
    let r = lit.radius(t);
    let b = &t.roles.border;
    if lit == Lit::Flush {
        return card_base(content, ground, r);
    }
    // A card's content keeps its own size while the card flies; its edge
    // flies on its own, so it outlines the moving card, not where it lands.
    let edge = |key: &str| {
        let rim = rim(r).key(key);
        match id {
            Some(id) => rim
                .matched(format!("pane-{key}-{id}"))
                .matched_motion(crate::ui::motion::stage(t)),
            None => rim,
        }
    };
    // Every card has the resting edge; focus fades its wider edge in over
    // it (`motion::focus_edge`), and out as focus leaves.
    let base = t.card_lift(card_base(content, ground, r));
    let frame = base.child(t.panel_rim(edge("rim")));
    if lit != Lit::Focused {
        return frame;
    }
    let width = t.space.focus_ring.width;
    let focus = crate::ui::motion::focus_edge(t);
    // A program can choose a background equal to CanvasText. Back the
    // thicker forced-colour focus rim with Canvas so one edge still reads.
    let frame = if t.forced {
        frame.child(
            edge("rim-backing")
                .border(width + t.space.hairline, t.roles.layer.ground.paint())
                .transition(focus),
        )
    } else {
        frame
    };
    frame.child(
        edge("rim-focus")
            .border(width, b.control.paint())
            .transition(focus),
    )
}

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
    if desk.phone.is_some() {
        return card.key(key).transition(crate::ui::motion::grow(t));
    }
    card.key(key.clone())
        .matched(key)
        .matched_crop()
        .matched_motion(crate::ui::motion::stage(t))
        .transition(crate::ui::motion::pane(t))
}

/// The stage's panes as one session's. Keyed by the session on screen, a
/// switch is a change of content, not panes arriving: the old session's
/// stage goes in one frame, with no exit of its own, and the new one's
/// mounts whole in that same frame, with no pane growing or flying in, so
/// two grids are never on screen together. Inside one session the key
/// holds, and a split, a close or zoom moves as it always has. A held
/// picture standing in keeps its session's key: a retry's own picture of
/// that session takes its place in the same stage, and a switch's stands
/// as it was until it has faded out.
pub(super) fn staged(desk: &Desk, root: El) -> El {
    let Some((session, landing)) = stage_key(desk) else {
        return root;
    };
    let stage = col()
        .key(format!("stage-{session}"))
        .grow(1.0)
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .transition(Transition::none())
        .child(root);
    if landing {
        stage.instant_entrances()
    } else {
        stage
    }
}

/// The session the stage is keyed by: a switch's held picture's while it
/// stands in, else the one on screen, else the held picture's while the
/// new connection has none of its own yet.
fn stage_key(desk: &Desk) -> Option<(u32, bool)> {
    let held = desk.link.stage.held.as_ref();
    let switching = desk.held_switch().and_then(|held| held.session);
    let session = switching.map(|session| (session, false));
    let session = session.or_else(|| desk.stage_session());
    session.or_else(|| Some((held?.session?, false)))
}
