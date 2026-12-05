//! Every enter and exit the desktop's views play, built in one place so
//! Reduce Motion is one switch. The springs come from the tokens
//! ([`MotionPairs`](super::tokens::MotionPairs)), which land at once under
//! Reduce Motion, and [`gate`] lands the rest (Rune's own default springs)
//! at once too. Views build no `Transition` or spring of their own: the
//! code-policy test `tests/policy/motion.rs` fails on one, so a new motion
//! site comes through here (or `phone::motion`, the phone's pages).

use rune::{Edge, Effect, SpringPair, Transition, Vec2};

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
            ("page", page(1.0, t)),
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
    }

    #[test]
    fn with_motion_every_transition_springs() {
        let moving = tokens(false);
        assert!(!moving.motion.reduced);
        for (name, transition) in all(&moving) {
            assert_ne!(transition.springs, SpringPair::NONE, "{name}");
        }
    }
}
