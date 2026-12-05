//! Every enter and exit the desktop's views play, built in one place so
//! Reduce Motion is one switch. The springs come from the tokens
//! ([`MotionPairs`](super::tokens::MotionPairs)), which land at once under
//! Reduce Motion, and [`gate`] lands the rest (Rune's own default springs)
//! at once too. Views build no `Transition` or spring of their own: the
//! code-policy test `tests/policy/motion.rs` fails on one, so a new motion
//! site comes through here (or `phone::motion`, the phone's pages).

use phux_design::State;
use rune::{Edge, Effect, El, SpringPair, Transition, Vec2};

use super::tokens::Tokens;

/// `transition` as the window plays it: whole under Reduce Motion, where
/// it lands in the frame it starts, fade and all.
pub(crate) fn gate(t: &Tokens, transition: Transition) -> Transition {
    if t.motion.reduced {
        transition.springs(SpringPair::NONE)
    } else {
        transition
    }
}

/// A fade in and out, on Rune's settle springs: scrims, notices, cards
/// that appear in place.
pub(crate) fn fade(t: &Tokens) -> Transition {
    gate(t, Transition::opacity())
}

/// A fade in and out on `springs`, a pair of the tokens'.
pub(crate) fn fade_on(springs: SpringPair, t: &Tokens) -> Transition {
    gate(t, Transition::opacity().springs(springs))
}

/// Slides in from `edge` and out to it on `springs`.
pub(crate) fn slide(edge: Edge, springs: SpringPair, t: &Tokens) -> Transition {
    gate(t, Transition::move_edge(edge).springs(springs))
}

/// Slides in from `edge` on `springs` and fades out where it is on their
/// exit: a toast, a drawer.
pub(crate) fn rise(edge: Edge, springs: SpringPair, t: &Tokens) -> Transition {
    gate(
        t,
        Transition::asymmetric(
            Transition::move_edge(edge).springs(springs),
            Transition::opacity().springs(springs),
        ),
    )
}

/// Grows in from the enter scale on the list spring and fades out on its
/// exit: a pane card arriving among its siblings.
pub(crate) fn grow(t: &Tokens) -> Transition {
    gate(
        t,
        Transition::asymmetric(
            Transition::scale(t.motion.enter_scale).springs(t.motion.list),
            Transition::opacity().springs(t.motion.list),
        ),
    )
}

/// Grows in from the enter scale on the list spring and shrinks out on its
/// exit, its place in the row closing behind it so its neighbours slide
/// together: a tab in its strip.
pub(crate) fn tuck(t: &Tokens) -> Transition {
    gate(
        t,
        Transition::scale(t.motion.enter_scale)
            .springs(t.motion.list)
            .hold_layout(),
    )
}

/// Grows in from the enter scale and shrinks back to it as it fades, on
/// the list springs: a desktop pane card a split brings or a close takes.
/// Its neighbours move into the room it leaves at once (`pop_layout`).
pub(crate) fn pane(t: &Tokens) -> Transition {
    gate(
        t,
        Transition::scale(t.motion.enter_scale).springs(t.motion.list),
    )
}

/// A split's container and the sides in it: no entrance of their own, so
/// a pane growing in (`pane`) or flying in shows at its own opacity. One
/// a close or zoom takes fades on the list's exit, as every removal does,
/// with the pane still in it.
pub(crate) fn split(t: &Tokens) -> Transition {
    gate(t, Transition::identity().springs(t.motion.list))
}

/// A blinking cursor's opacity, fading between its phases on the fade
/// curve; under Reduce Motion it flips, as the Mac's cursor blinks on.
pub(crate) fn caret(glow: &rune::Live<f32>, t: &Tokens) -> rune::live::Binding<f32> {
    if t.motion.reduced {
        return glow.into();
    }
    let curve = t.motion.fade;
    let [x1, y1, x2, y2] = [0, 1, 2, 3].map(|i| curve.cubic_bezier.get(i).copied().unwrap_or(0.0));
    glow.smooth_with(rune::Curve::tween(
        curve.duration,
        rune::Easing::cubic(x1, y1, x2, y2),
    ))
}

/// A page that slides a whole width: in from `-way`, out toward `way`
/// (`-1` is the leading edge), on the page springs.
pub(crate) fn page(way: f32, t: &Tokens) -> Transition {
    let toward = |x: f32| Effect {
        offset_fraction: Vec2::new(x, 0.0),
        ..Effect::IDENTITY
    };
    gate(
        t,
        Transition {
            insertion: toward(-way),
            removal: toward(way),
            ..Transition::offset(0.0, 0.0)
        }
        .springs(t.motion.page),
    )
}

/// A pair entering on `enter` and leaving on `exit`, both springs of the
/// tokens'.
pub(crate) const fn pair(enter: rune::Spring, exit: rune::Spring) -> SpringPair {
    SpringPair::new(enter, exit)
}

/// Slides in from `edge` fading up, and back out to it fading away, on
/// `springs`: a band that drops from the window's top.
pub(crate) fn slide_fade(edge: Edge, springs: SpringPair, t: &Tokens) -> Transition {
    gate(
        t,
        Transition::move_edge(edge)
            .combined(Transition::opacity())
            .springs(springs),
    )
}

/// A toast: it rises from the bottom edge on the pop spring, over any
/// it replaces, and leaves fading as it sinks a step, on the pop's exit.
pub(crate) fn toast(t: &Tokens) -> Transition {
    gate(
        t,
        Transition::asymmetric(
            Transition::move_edge(Edge::Bottom),
            Transition::offset(0.0, t.space.s4).combined(Transition::opacity()),
        )
        .springs(t.motion.pop),
    )
}

/// What holds a modal's scrim and its card: it arrives as nothing, so each
/// plays its own entrance (Rune plays one only where the parent's did
/// not), and leaves fading on `springs`, taking both with it.
pub(crate) fn holder(springs: SpringPair, t: &Tokens) -> Transition {
    gate(
        t,
        Transition::asymmetric(Transition::identity(), Transition::opacity()).springs(springs),
    )
}

/// The growth stack a list's rows open and shut in: a row that arrives
/// grows from nothing on the list spring and one that leaves closes, the
/// rows below following, clipped as they move and never feathered.
pub(crate) const fn rows(t: &Tokens) -> rune::GrowthSpec {
    rune::GrowthSpec {
        spring: t.motion.list.enter,
        edge: rune::StreamEdge {
            name: "rows",
            mask_max: 0.0,
            word_fade: 0.0,
            clip: true,
            ..rune::growth::edge::NO_MASK
        },
    }
}

/// The spring a row of [`rows`] folds open and shut on, however far.
pub(crate) const fn fold(t: &Tokens) -> rune::Spring {
    t.motion.list.enter
}

/// The recolour curve as Rune times it.
fn recolor_curve(t: &Tokens) -> rune::Curve {
    let c = t.motion.recolor;
    let b = |i: usize| c.cubic_bezier.get(i).copied().unwrap_or_default();
    rune::Curve::tween(c.duration, rune::Easing::cubic(b(0), b(1), b(2), b(3)))
}

/// A status mark keyed by its state, so a new state crossfades over the
/// old on the recolour curve. Work under way breathes on the pulse loop;
/// a state that needs you arrives with a small pop and then holds still.
/// Under Reduce Motion it changes at once and holds still; behind another
/// window work holds still too, so a busy agent doesn't keep a window
/// nobody is looking at drawing every frame.
pub(crate) fn status_mark(e: El, state: State, t: &Tokens) -> El {
    if t.motion.reduced {
        return e.transition(Transition::none());
    }
    match state {
        State::NeedsYou => e.transition(
            Transition::asymmetric(
                Transition::scale(t.motion.notice_scale).allow_small_scale(),
                Transition::opacity(),
            )
            .springs(t.motion.pop),
        ),
        State::Working if t.motion.breathe => recolored(e, t).looping(pulse(t)),
        _ => recolored(e, t),
    }
}

/// One of the words that take turns in a place (a row's place and its
/// state's word), keyed apart: the one leaving fades out as the one
/// arriving fades in over it, on the recolour curve, as the state's mark
/// beside them does. Under Reduce Motion it changes at once.
pub(crate) fn turn(e: El, t: &Tokens) -> El {
    if t.motion.reduced {
        return e.transition(Transition::none());
    }
    recolored(e, t)
}

/// The place words take turns in ([`turn`]): their crossfade overlaps
/// by design.
pub(crate) fn turns(e: El) -> El {
    e.motion_intent(rune::MotionIntent::COMPOSITE)
}

fn recolored(e: El, t: &Tokens) -> El {
    let curve = recolor_curve(t);
    e.transition(Transition::opacity())
        .transition_motion(curve, curve)
}

/// The pulse loop: full opacity down to the token's trough and back, once
/// a period. It starts and rests at full.
fn pulse(t: &Tokens) -> rune::LoopSpec {
    let p = t.motion.pulse;
    rune::LoopSpec::opacity(f64::from(p.period), 0.0, 1.0, p.min_opacity)
}

/// A dragged row lifted off the list: raised over its neighbours on the
/// floating tier's shadow, a touch larger, following the pointer `dy`
/// exactly. Under Reduce Motion it does not grow.
pub(crate) fn lifted(e: El, dy: f32, ground: rune::Color, t: &Tokens) -> El {
    let e = t
        .elevate_panel(e.fill(ground), super::tokens::Tier::Floating)
        .raise()
        .offset(0.0, dy)
        .offset_motion(rune::Anim::INSTANT);
    if t.motion.reduced {
        e
    } else {
        e.scale(t.motion.lift_scale)
            .scale_motion(t.motion.select.enter)
    }
}

/// A dropped row settling into its place on the list spring, still over
/// the rows it passes on its `ground`, so their words never show through.
pub(crate) fn landing(e: El, ground: rune::Color, t: &Tokens) -> El {
    aside(e.fill(ground), 0.0, t).raise()
}

/// A row of the sidebar's list: it grows open and shuts with its space
/// (`rows`). Leaving, it also fades on the press spring, quicker than its
/// space closes, so it is gone before the rows below cross where it stood.
/// It arrives as nothing, so the selection can fly into it.
pub(crate) fn list_row(e: El, t: &Tokens) -> El {
    e.transition(holder(t.motion.press, t))
}

/// A row stepping aside by `dy` for a dragged one, on the list spring.
pub(crate) fn aside(e: El, dy: f32, t: &Tokens) -> El {
    e.offset(0.0, dy).offset_motion(t.motion.list.enter)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tokens::Inputs;

    fn tokens(reduce_motion: bool) -> std::rc::Rc<Tokens> {
        Tokens::resolve(&Inputs {
            reduce_motion,
            ..Inputs::system(true)
        })
    }

    /// Every transition this module builds, by name.
    fn all(t: &Tokens) -> Vec<(&'static str, Transition)> {
        let m = &t.motion;
        vec![
            ("fade", fade(t)),
            ("fade_on", fade_on(m.drawer, t)),
            ("slide", slide(Edge::Bottom, m.drawer, t)),
            ("rise", rise(Edge::Top, m.pop, t)),
            ("grow", grow(t)),
            ("tuck", tuck(t)),
            ("pane", pane(t)),
            ("split", split(t)),
            ("page", page(1.0, t)),
            ("slide_fade", slide_fade(Edge::Top, m.pop, t)),
            ("holder", holder(m.pop, t)),
            ("toast", toast(t)),
            ("enter", t.enter()),
            ("sheet", crate::ui::phone::motion::sheet(t)),
            ("level", crate::ui::phone::motion::level(true, t)),
            ("drift", crate::ui::phone::motion::drift(m.drawer, t)),
            (
                "holding",
                crate::ui::phone::motion::holding(crate::ui::phone::motion::sheet(t)),
            ),
        ]
    }

    #[test]
    fn reduce_motion_lands_every_transition_and_spring_at_once() {
        let still = tokens(true);
        assert!(still.motion.reduced);
        for (name, transition) in all(&still) {
            assert_eq!(transition.springs, SpringPair::NONE, "{name}");
        }
        let m = &still.motion;
        for (name, springs) in [
            ("press", m.press),
            ("control", m.control),
            ("select", m.select),
            ("list", m.list),
            ("pop", m.pop),
            ("drawer", m.drawer),
            ("page", m.page),
            ("settle", m.settle),
        ] {
            assert_eq!(springs, SpringPair::NONE, "{name}");
        }
        assert_eq!(still.kit.motion.control, rune::Spring::NONE);
        assert_eq!(rows(&still).spring, rune::Spring::NONE);
        assert_eq!(fold(&still), rune::Spring::NONE);
    }

    #[test]
    fn with_motion_every_transition_springs() {
        let moving = tokens(false);
        assert!(!moving.motion.reduced);
        for (name, transition) in all(&moving) {
            assert_ne!(transition.springs, SpringPair::NONE, "{name}");
        }
        assert_eq!(rows(&moving).spring, moving.motion.list.enter);
        assert_eq!(fold(&moving), moving.motion.list.enter);
        assert!(
            rows(&moving).edge.clip,
            "a growing row never draws past itself"
        );
    }

    #[test]
    fn the_recolour_curve_is_the_tokens() {
        let t = tokens(false);
        let curve = recolor_curve(&t);
        assert!((curve.logical_duration() - t.motion.recolor.duration).abs() < 1e-6);
    }
}
