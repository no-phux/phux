//! The design springs as Rune pairs, their Snappy form (`[rune] motion`)
//! and their Reduce Motion form.

use phux_config_core::rune::MotionStyle;
use phux_design::tokens as tok;
use rune::{Spring, SpringPair};

/// How long Snappy's springs and curves run, against the house's.
pub(crate) const SNAPPY: f32 = 0.8;

/// The design springs as Rune pairs, the curves and loops, and the enter scale.
///
/// Every animated transition in the window takes its springs from here (a
/// code-policy test, `tests/policy/motion.rs`, holds the views to it), so
/// Reduce Motion is one switch: [`Self::for_motion`] lands every pair at
/// once, travel, scale and fade alike, and the person's animation style
/// another ([`Self::for_style`]).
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

    /// [`Self::for_style`] in a window: loops breathe only while it is
    /// active and anything moves at all.
    pub(crate) fn for_window(style: MotionStyle, reduce: bool, active: bool) -> Self {
        let motion = Self::for_style(style, reduce);
        Self {
            breathe: active && !motion.reduced,
            ..motion
        }
    }

    /// The pairs for the person's `[rune] motion` style and the system's
    /// Reduce Motion: Off is Reduce Motion's pairs whatever the system
    /// says, Snappy the house springs [`SNAPPY`] as long with the same
    /// bounce, Natural the house's.
    pub(crate) fn for_style(style: MotionStyle, reduce: bool) -> Self {
        if reduce || style == MotionStyle::Off {
            return Self::for_motion(true);
        }
        let house = Self::house();
        if style == MotionStyle::Snappy {
            house.quickened(SNAPPY)
        } else {
            house
        }
    }

    /// Every spring and curve `k` times as long; bounce, loops and scales
    /// kept.
    fn quickened(self, k: f32) -> Self {
        let spring = |s: Spring| Spring::new(s.duration * k, s.bounce);
        let pair = |p: SpringPair| SpringPair::new(spring(p.enter), spring(p.exit));
        let curve = |c: tok::Curve| tok::Curve {
            duration: c.duration * k,
            ..c
        };
        Self {
            press: pair(self.press),
            control: pair(self.control),
            select: pair(self.select),
            list: pair(self.list),
            pop: pair(self.pop),
            drawer: pair(self.drawer),
            page: pair(self.page),
            settle: pair(self.settle),
            fade: curve(self.fade),
            recolor: curve(self.recolor),
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Inputs, Tokens};
    use super::*;

    /// Snappy runs every house spring and curve at [`SNAPPY`] of its
    /// length with the same bounce; Off is Reduce Motion's pairs, and Reduce
    /// Motion wins over any style.
    #[test]
    fn the_animation_style_quickens_or_stills_every_spring() {
        let house = MotionPairs::for_motion(false);
        let snappy = MotionPairs::for_style(MotionStyle::Snappy, false);
        let k = SNAPPY;
        for (fast, slow) in [
            (snappy.press, house.press),
            (snappy.drawer, house.drawer),
            (snappy.settle, house.settle),
            (snappy.page, house.page),
        ] {
            for (f, s) in [(fast.enter, slow.enter), (fast.exit, slow.exit)] {
                assert!((f.duration - k * s.duration).abs() < 1e-6, "{f:?} {s:?}");
                assert!((f.bounce - s.bounce).abs() < f32::EPSILON);
            }
        }
        assert!((snappy.fade.duration - k * house.fade.duration).abs() < 1e-6);
        assert!(!snappy.reduced && snappy.breathe);
        assert_eq!(MotionPairs::for_style(MotionStyle::Natural, false), house);
        let still = MotionPairs::for_motion(true);
        assert_eq!(MotionPairs::for_style(MotionStyle::Off, false), still);
        assert_eq!(MotionPairs::for_style(MotionStyle::Snappy, true), still);
        let off = Tokens::resolve(&Inputs {
            motion: MotionStyle::Off,
            ..Inputs::system(true)
        });
        assert!(off.motion.reduced && !off.motion.breathe);
    }
}
