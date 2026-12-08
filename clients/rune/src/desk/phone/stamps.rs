//! When each touch happened, as the host stamped it. Rune's drag carries no
//! time, and a frame can land several moves at once, so a speed timed on
//! the app clock depends on when frames happened to run. The native host
//! sends every touch with its own timestamp (`UITouch.timestamp`); the
//! drag a touch makes is found again by where it is, and timed by it.

use rune::Drag;

use super::super::Desk;

/// How many of the latest touches are kept: more than a frame's coalesced
/// moves across every finger.
const KEPT: usize = 32;

/// The latest host touches: where each was, and when.
#[derive(Debug, Clone, Default)]
pub(crate) struct Stamps {
    seen: std::collections::VecDeque<([f32; 2], f64)>,
}

impl Stamps {
    /// A host touch at `at` (window points), `seconds` on the host's clock.
    pub(crate) fn record(&mut self, at: [f32; 2], seconds: f64) {
        if self.seen.len() == KEPT {
            self.seen.pop_front();
        }
        self.seen.push_back((at, seconds));
    }

    /// The host's time for a step at `at`: the latest touch there, else the
    /// latest of any (the drag came from one of them). `None` off the
    /// native host, where the app clock times every step.
    #[expect(
        clippy::float_cmp,
        reason = "the same reported point, passed through unchanged"
    )]
    fn at(&self, at: [f32; 2]) -> Option<f64> {
        let mut latest = self.seen.iter().rev();
        let found = latest.clone().find(|(point, _)| *point == at);
        found.or_else(|| latest.next()).map(|(_, seconds)| *seconds)
    }
}

impl Desk {
    /// When `drag`'s step happened, on the clock gestures are timed by: the
    /// host's stamp for the touch that made it, else the app clock. One
    /// gesture never mixes the two: a host that stamps one touch stamps
    /// them all.
    pub(super) fn touch_time(&self, drag: &Drag) -> f64 {
        self.touch_stamp(drag).unwrap_or(self.clock)
    }

    /// The host's stamp for `drag`'s step, if a native host sent it.
    pub(super) fn touch_stamp(&self, drag: &Drag) -> Option<f64> {
        let phone = self.phone.as_ref()?;
        phone.stamps.at(drag.window_point())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_takes_its_own_touchs_time_else_the_latest() {
        let mut stamps = Stamps::default();
        assert_eq!(stamps.at([1.0, 2.0]), None, "no host: the app clock");
        stamps.record([1.0, 2.0], 10.0);
        stamps.record([1.0, 6.0], 10.008);
        stamps.record([1.0, 9.0], 10.012);
        assert_eq!(stamps.at([1.0, 6.0]), Some(10.008));
        assert_eq!(stamps.at([5.0, 5.0]), Some(10.012));
        for k in 0..KEPT {
            stamps.record([0.0, 0.0], 11.0 + f64::from(u32::try_from(k).unwrap()));
        }
        assert_eq!(stamps.seen.len(), KEPT, "only the latest are kept");
        assert_eq!(stamps.at([1.0, 6.0]), Some(42.0));
    }
}
