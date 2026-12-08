//! How every phone page comes and goes, each the way its swipe takes it
//! away ([`crate::desk::phone::dismiss`]): the terminal is the root;
//! Sessions is its drawer from the left edge (the navigation layer's own
//! drift and frost); every other page is a sheet that rises from below and
//! lowers again; Settings goes a level in from the trailing edge and comes
//! back out. Pages that share a direction share a spring, and under Reduce
//! Motion every one lands at once: the springs are the tokens', which are
//! [`SpringPair::NONE`](rune::SpringPair::NONE) then
//! ([`MotionPairs::for_motion`](crate::ui::tokens::MotionPairs::for_motion)).
use rune::{Edge, Effect, Transition, Vec2};

use crate::ui::tokens::Tokens;

/// A sheet rises by its whole height on the drawer spring and lowers the
/// same way, whole and opaque both ways, as a system sheet does: a sheet
/// fading as it lowered let the terminal's text read through its own.
/// It fades only over the last sliver, once it is nearly off the screen.
pub(in crate::ui) fn sheet(p: &Tokens) -> Transition {
    Transition::move_edge(Edge::Bottom)
        .fade_last(0.01)
        .springs(p.motion.drawer)
}

/// A Settings level: one `deeper` than the list comes in from the trailing
/// edge and goes back out to it; the list it covers drifts toward the
/// leading edge as far as Sessions drifts in from it, and dims, and comes
/// back from there.
pub(in crate::ui) fn level(deeper: bool, p: &Tokens) -> Transition {
    let effect = if deeper {
        Effect {
            offset_fraction: Edge::Trailing.direction(),
            ..Effect::IDENTITY
        }
    } else {
        Effect {
            offset: Vec2::new(-p.space.s16, 0.0),
            opacity: 0.0,
            ..Effect::IDENTITY
        }
    };
    let level = Transition {
        insertion: effect,
        removal: effect,
        ..Transition::identity()
    };
    // A level is an opaque page: it goes back out whole, as it came, so the
    // list it uncovers never reads through it.
    let level = if deeper { level.fade_last(0.01) } else { level };
    level.springs(p.motion.page)
}

/// Sessions' list: it drifts in from the leading edge as far as a Settings
/// level's cover drifts out, fading, on `springs` (a pair of the tokens').
pub(in crate::ui) fn drift(springs: rune::SpringPair, p: &Tokens) -> Transition {
    Transition::offset(-p.space.s16, 0.0)
        .combined(Transition::opacity())
        .springs(springs)
}

/// `page`'s coming and going while a finger carries it: a live offset
/// moves it on from where the finger lets go, at the finger's speed
/// ([`crate::desk::phone::dismiss`], [`crate::desk::phone::follow`]), so
/// it enters and leaves with no move of its own, only fading over the
/// last sliver of its spring once it is off the screen. Without this a
/// committed swipe would stall at the lift and start again from rest.
pub(in crate::ui) fn carried(page: Transition) -> Transition {
    let still = Transition::identity().fade_last(0.01);
    Transition {
        insertion: Effect::IDENTITY,
        removal: still.removal,
        ..page
    }
}

/// What a page's holder (its modal, its scrim) wears: it arrives as
/// nothing, so the page inside it plays its own entrance (Rune plays an
/// entering effect only where its parent's did not), and it leaves as
/// `page` does, taking the page with it.
pub(in crate::ui) fn holding(page: Transition) -> Transition {
    Transition::asymmetric(Transition::identity(), page).springs(page.springs)
}
