//! The design springs as Rune pairs, and their Reduce Motion form.

use phux_design::tokens as tok;
use rune::{Spring, SpringPair};

/// The design springs as Rune pairs, the curves and loops, and the enter scale.
///
/// Every animated transition in the window takes its springs from here (a
/// code-policy test, `tests/policy/motion.rs`, holds the views to it), so
/// Reduce Motion is one switch: [`Self::for_motion`] lands every pair at
/// once, travel, scale and fade alike.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MotionPairs {
    pub(crate) press: SpringPair,
    pub(crate) control: SpringPair,
    pub(crate) select: SpringPair,
    pub(crate) list: SpringPair,
    pub(crate) pop: SpringPair,
    pub(crate) drawer: SpringPair,
    pub(crate) page: SpringPair,
    pub(crate) settle: SpringPair,
    pub(crate) fade: tok::Curve,
    pub(crate) recolor: tok::Curve,
    pub(crate) pulse: tok::Pulse,
    pub(crate) shimmer: f32,
    pub(crate) indeterminate: f32,
    pub(crate) enter_scale: f32,
    /// What a status mark that needs you grows from as it arrives: small
    /// enough to catch the eye, gone in one pop.
    pub(crate) notice_scale: f32,
    /// What a dragged row grows to as it lifts: the enter scale's step,
    /// the other way.
    pub(crate) lift_scale: f32,
    /// Whether these are Reduce Motion's pairs: every spring lands at once,
    /// and views that run their own clocks (the galaxy, the onboarding fox)
    /// hold still.
    pub(crate) reduced: bool,
    /// Whether loops that only say work is under way run: not under Reduce
    /// Motion, nor while the window is behind another. A visible window
    /// draws every display frame for as long as one runs; a hidden or
    /// covered one Rune stops drawing at all.
    pub(crate) breathe: bool,
}

const fn spring(s: tok::Spring) -> Spring {
    Spring::new(s.duration, s.bounce)
}

const fn pair(p: tok::SpringPair) -> SpringPair {
    SpringPair::new(spring(p.enter), spring(p.exit))
}

impl MotionPairs {
    const fn house() -> Self {
        let m = &tok::MOTION;
        Self {
            press: pair(m.spring.press),
            control: pair(m.spring.control),
            select: pair(m.spring.select),
            list: pair(m.spring.list),
            pop: pair(m.spring.pop),
            drawer: pair(m.spring.drawer),
            page: pair(m.spring.page),
            settle: pair(m.spring.settle),
            fade: m.curve.fade,
            recolor: m.curve.recolor,
            pulse: m.r#loop.pulse,
            shimmer: m.r#loop.shimmer.period,
            indeterminate: m.r#loop.indeterminate.period,
            enter_scale: m.enter_scale,
            notice_scale: 0.6,
            lift_scale: 2.0 - m.enter_scale,
            reduced: false,
            breathe: true,
        }
    }

    /// The house pairs, or under Reduce Motion the same pairs landing at
    /// once: [`SpringPair::NONE`] enters and leaves in the frame it starts,
    /// where Rune's own reduction would still fade an opacity over a
    /// fraction of a second.
    pub(crate) const fn for_motion(reduce: bool) -> Self {
        let house = Self::house();
        if !reduce {
            return house;
        }
        let still = SpringPair::NONE;
        Self {
            press: still,
            control: still,
            select: still,
            list: still,
            pop: still,
            drawer: still,
            page: still,
            settle: still,
            reduced: true,
            breathe: false,
            ..house
        }
    }
}
