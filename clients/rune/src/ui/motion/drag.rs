//! A list a drag is under way in: the item lifted off it, the ones
//! stepping aside, and the item landing in its place.

use rune::El;

use super::super::tokens::Tokens;

/// An item of a list a drag is under way in (a sidebar row, a tab),
/// standing as `stance` says along its list: down it, or `across` it.
pub(crate) fn stance(
    e: El,
    stance: crate::desk::Stance,
    across: bool,
    ground: rune::Color,
    t: &Tokens,
) -> El {
    use crate::desk::Stance;
    let along = |d: f32| if across { [d, 0.0] } else { [0.0, d] };
    // A tab's place in the strip moves on the spring its offset does: a
    // drop that moves it and clears its lift in one commit carries it on
    // from where it was let go. (The sidebar's rows are a growth list,
    // which does that already.)
    let e = if across && !matches!(stance, Stance::Lifted(_)) {
        e.token_motion(t.motion.list.enter)
    } else {
        e
    };
    match stance {
        Stance::Lifted(d) => lifted(e, along(d), ground, t),
        Stance::Landing => landing(e, ground, t),
        Stance::Aside(d) => aside(e, along(d), t),
        Stance::Rest => aside(e, [0.0; 2], t),
    }
}

/// A dragged item lifted off its list: raised over its neighbours on the
/// floating tier's shadow, a touch larger, following the pointer `by`
/// exactly. Under Reduce Motion it does not grow. Its ground is there from
/// the first frame: one fading in would let what it passes show through.
fn lifted(e: El, [dx, dy]: [f32; 2], ground: rune::Color, t: &Tokens) -> El {
    let e = t
        .elevate_panel(
            e.fill(ground).motion(rune::Spring::NONE),
            super::super::tokens::Tier::Floating,
        )
        .raise()
        .offset(dx, dy)
        .offset_motion(rune::Anim::INSTANT);
    if t.motion.reduced {
        e
    } else {
        e.scale(t.motion.lift_scale)
            .scale_motion(t.motion.select.enter)
    }
}

/// A sidebar row the server's news carries past its neighbours: it
/// stands on the sidebar's `ground`, there from the first frame (one that
/// faded in would let their words show through), while its slot still
/// glides on its own spring.
pub(crate) fn carried(e: El, ground: rune::Color) -> El {
    e.fill(ground).motion(rune::Spring::NONE)
}

/// A dropped row settling into its place on the list spring, still over
/// the rows it passes on its `ground`, so their words never show through.
fn landing(e: El, ground: rune::Color, t: &Tokens) -> El {
    aside(e.fill(ground), [0.0; 2], t).raise()
}

/// An item stepping aside `by` for a dragged one, on the list spring.
fn aside(e: El, [dx, dy]: [f32; 2], t: &Tokens) -> El {
    e.offset(dx, dy).offset_motion(t.motion.list.enter)
}
