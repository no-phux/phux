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

mod drag;
mod fade;
pub(crate) use drag::{carried, stance};
pub(crate) use fade::{Fade, dimmed, faded, risen};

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

/// Connection feedback rises a few points as it fades in, and fades out
/// where it is, on the window's clock (`fade`): it comes and goes with a
/// background reconnect, which never asks the workspace to animate.
pub(crate) fn connection_notice(e: El, fade: &Fade, t: &Tokens) -> El {
    // The card and its text are one surface; their children have no
    // independent entrance when the card itself is already doing the work.
    let e = e
        .instant_changes()
        .instant_entrances()
        .transition(Transition::none());
    risen(e, fade, t.space.s1, t.motion.control, t)
}

/// The share of an entrance's presence its fade runs over, from its start.
const SOLID_IN: (f32, f32) = (0.0, 0.3);
/// The share of an exit's presence its fade runs over, from its start.
const SOLID_OUT: (f32, f32) = (0.6, 1.0);

/// `transition` with its fade run over only the near end of its presence,
/// as Spotlight's and a sheet's are: solid within a few frames of arriving
/// while its scale carries on, gone within a few of leaving, so the
/// terminal under a panel never reads through the panel's words.
pub(crate) const fn solid_soon(mut transition: Transition) -> Transition {
    transition.insertion.opacity_window = SOLID_IN;
    transition.removal.opacity_window = SOLID_OUT;
    transition
}

/// What holds a modal: its scrim, or the holder of its scrim and card. It
/// fades on the pop spring, solid as soon as the panel it carries
/// ([`solid_soon`]), so the two arrive and leave as one.
pub(crate) fn modal(t: &Tokens) -> Transition {
    gate(t, solid_soon(Transition::opacity().springs(t.motion.pop)))
}

/// What a key summons and sends away whole: the palette shows complete in
/// the frame its key lands and is gone in the frame Escape does, nothing
/// in it fading or growing in, as the menus it stands for open.
pub(crate) fn at_once(e: El) -> El {
    e.instant_entrances().transition(Transition::none())
}

/// What a person's typing replaces: it lands at once with each key, as a
/// search's results and their count do (`El::instant_changes`), and says
/// so to the motion checks, which read its steps, swaps and a row gone
/// for one key and back with the next as typing's, not as jumps or blinks.
pub(crate) fn typed(e: El) -> El {
    e.instant_changes()
        .motion_intent(rune::MotionIntent::TYPING | rune::MotionIntent::PULSE)
}

/// One thing replacing another in place on `springs`, fading through: the
/// one leaving is gone by halfway, the one coming shows from halfway, so
/// their words never read over each other. Settings' categories.
pub(crate) fn swap(springs: SpringPair, t: &Tokens) -> Transition {
    let mut swap = Transition::opacity().springs(springs);
    swap.insertion.opacity_window = (0.5, 1.0);
    swap.removal.opacity_window = (0.5, 1.0);
    gate(t, swap)
}

/// A hit area that takes its size at once, as the pointer needs it, and
/// says so to the motion checks (`MotionIntent::STEP`).
pub(crate) fn steps(e: El) -> El {
    e.frame_motion(rune::Anim::INSTANT)
        .motion_intent(rune::MotionIntent::STEP)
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

/// The springs the stage moves on: a pane moving to its new place (a
/// split, a close, zoom, a focus), the one a split brings growing in
/// beside it or a close takes, their rims and title rows. The press
/// springs, about a tenth of a second with no bounce: a split or a close
/// shows where things went and is done, rather than being watched. A
/// switch to another tab moves nothing at all (`Desk::land_tab_change`).
pub(crate) const fn stage_pair(t: &Tokens) -> SpringPair {
    t.motion.press
}

/// [`stage_pair`]'s entrance: what a pane moving to its new place rides.
pub(crate) const fn stage(t: &Tokens) -> rune::Spring {
    stage_pair(t).enter
}

/// Grows in from the enter scale and shrinks back to it as it fades, on
/// the stage's springs: a desktop pane card a split brings or a close
/// takes, on the spring its neighbour moves aside on.
pub(crate) fn pane(t: &Tokens) -> Transition {
    gate(
        t,
        Transition::scale(t.motion.enter_scale).springs(stage_pair(t)),
    )
}

/// A pane's title row, coming in and going as a split, a close or zoom
/// gives the pane one or takes it: it slides down from the pane's top
/// edge and back up behind it, on the stage's spring both ways, so the
/// terminal under it moves with it and never shows through it.
pub(crate) fn title_row(t: &Tokens) -> Transition {
    slide(Edge::Top, pair(stage(t), stage(t)), t)
}

/// The focused pane's edge, faded in and out over the resting one on the
/// stage's spring as focus comes and goes: it changes width as well as
/// colour, and a width can't move.
pub(crate) fn focus_edge(t: &Tokens) -> Transition {
    fade_on(pair(stage(t), stage(t)), t)
}

/// A divider between panes, fading in and out with the split that brings
/// or takes it, on the stage's springs.
pub(crate) fn divider(t: &Tokens) -> Transition {
    fade_on(stage_pair(t), t)
}

/// The visible bell's lit edge over a pane: on and off on the press
/// springs, a blink you catch rather than watch.
pub(crate) fn bell(t: &Tokens) -> Transition {
    fade_on(t.motion.press, t)
}

/// A split's container and the sides in it: no entrance of their own, so
/// a pane growing in (`pane`) or flying in shows at its own opacity. One
/// a close or zoom takes fades on the stage's exit, as every removal
/// does, with the pane still in it.
pub(crate) fn split(t: &Tokens) -> Transition {
    gate(t, Transition::identity().springs(stage_pair(t)))
}

/// The spring a mouse wheel's notches and the page keys travel through a
/// pane's history on (`desk::mouse::ease`): the press spring's, about
/// 130 ms with no bounce, so the rows never pass where they stop, as a
/// browser eases a notch. `None` under Reduce Motion: the rows land whole.
pub(crate) const fn wheel(t: &Tokens) -> Option<rune::Spring> {
    if t.motion.reduced {
        None
    } else {
        Some(t.motion.press.enter)
    }
}

/// [`wheel`]'s spring for a travel of `points`: slowed where its pull
/// would pass `most` pt/s², so a page glides as evenly as a notch, only
/// longer.
pub(crate) fn wheel_travel(spring: rune::Spring, points: f32, most: f32) -> rune::Spring {
    let tau = std::f32::consts::TAU;
    let omega = tau / spring.duration;
    let fits = (most / points.abs().max(1.0)).sqrt();
    if fits >= omega {
        spring
    } else {
        spring.with_duration(tau / fits)
    }
}

/// A history rail's thumb: it widens under the pointer on the control
/// spring, and follows the history it shows at once, the part of a row a
/// glide draws included, so it never lags the text.
pub(crate) fn rail_thumb(e: El, t: &Tokens) -> El {
    e.frame_motion(t.motion.control.enter)
        .offset_motion(rune::Anim::INSTANT)
}

/// A pane under a pinch (`desk::gestures`): `Some((scale, true))` follows
/// the fingers at once; `Some((1.0, false))` settles back on the stage's
/// spring once they let go or the zoom takes over.
pub(crate) fn pinched(e: El, pinch: Option<(f32, bool)>, t: &Tokens) -> El {
    match pinch {
        Some((scale, true)) => e.scale(scale).scale_motion(rune::Anim::INSTANT),
        Some((scale, false)) => e.scale(scale).scale_motion(stage(t)),
        None => e,
    }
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

/// A toast: it rises from the bottom edge on the pop spring, solid early
/// in its rise, over any it replaces; one leaving fades where it is, gone
/// early in the pop's exit ([`solid_soon`]), so two toasts' words never
/// read over each other and nothing sinks back the way it came.
pub(crate) fn toast(t: &Tokens) -> Transition {
    gate(
        t,
        solid_soon(
            Transition::asymmetric(
                Transition::move_edge(Edge::Bottom).combined(Transition::opacity()),
                Transition::opacity(),
            )
            .springs(t.motion.pop),
        ),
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

/// A row of the sidebar's list: it grows open and shuts with its space
/// (`rows`). Leaving, it also fades on the press spring, quicker than its
/// space closes, so it is gone before the rows below cross where it stood.
/// It arrives as nothing, so the selection can fly into it.
pub(crate) fn list_row(e: El, t: &Tokens) -> El {
    e.transition(holder(t.motion.press, t))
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
            ("divider", divider(t)),
            ("page", page(1.0, t)),
            ("slide_fade", slide_fade(Edge::Top, m.pop, t)),
            ("holder", holder(m.pop, t)),
            ("modal", modal(t)),
            ("swap", swap(m.select, t)),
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

    /// A split, a close and zoom move the stage on the press springs, done
    /// in about a tenth of a second, its panes, dividers and rims alike.
    #[test]
    fn the_stage_moves_in_about_a_tenth_of_a_second() {
        let t = tokens(false);
        assert_eq!(stage_pair(&t), t.motion.press);
        assert!(stage(&t).duration <= 0.12, "{:?}", stage(&t));
        assert!(stage_pair(&t).exit.duration <= 0.12);
        for (name, transition) in [
            ("pane", pane(&t)),
            ("split", split(&t)),
            ("divider", divider(&t)),
        ] {
            assert_eq!(transition.springs, stage_pair(&t), "{name}");
        }
        assert_eq!(stage(&tokens(true)), rune::Spring::NONE);
    }

    #[test]
    fn the_recolour_curve_is_the_tokens() {
        let t = tokens(false);
        let curve = recolor_curve(&t);
        assert!((curve.logical_duration() - t.motion.recolor.duration).abs() < 1e-6);
    }
}
