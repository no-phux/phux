//! How far a finger went, and how fast it left.

use rune_motion::VelocityTracker;

/// A lift at least this fast (points a second) along the drag commits it.
const FLICK: f32 = 450.0;
/// A finger still for this long before lifting throws nothing.
const SETTLE: f64 = 0.1;

/// Travel along one axis and its speed: a least-squares fit over the last
/// 100 ms of samples, each at its own touch's time ([`crate::desk::Desk::touch_time`]),
/// as a phone's own scroll views and pagers estimate a lift. The same
/// flick then commits and coasts alike however frames happened to land.
#[derive(Debug, Clone)]
pub(crate) struct Across {
    pub(super) dx: f32,
    /// The fit, and when its newest sample was taken.
    tracker: VelocityTracker<f32>,
    sampled: f64,
    /// Past the commit point, so the detent ticks once per crossing.
    pub(super) past: bool,
}

impl Across {
    /// A finger landing at `time`: no travel yet, itself a sample.
    pub(in crate::desk::phone) fn new(time: f64) -> Self {
        let mut tracker = VelocityTracker::new();
        tracker.add(time, 0.0);
        Self {
            dx: 0.0,
            tracker,
            sampled: time,
            past: false,
        }
    }

    /// Whether a move to `dx` leaves the finger where it was. Rune lifts a
    /// finger as one last move to where it lifted, then the release, in
    /// one frame, and lands a drag's moves at once; a move that goes
    /// nowhere must leave that frame to the release, which hands the page
    /// to its spring.
    #[expect(
        clippy::float_cmp,
        reason = "the same reported point, not a computed one"
    )]
    pub(in crate::desk::phone) fn still(&self, dx: f32) -> bool {
        dx == self.dx
    }

    /// The finger at `dx` at `time`. Moves one frame delivers together may
    /// share a time: each still counts toward the fit, and distance always
    /// follows the last.
    pub(in crate::desk::phone) fn sample(&mut self, dx: f32, time: f64) {
        self.tracker.add(time, dx);
        self.sampled = self.sampled.max(time);
        self.dx = dx;
    }

    /// The lift's speed along the drag, points a second, at `time` on the
    /// samples' clock. A finger that rested has none left to throw with,
    /// whatever the roll-off of its lift adds: the fit stops at a 40 ms
    /// gap between samples, and nothing is thrown [`SETTLE`] after the
    /// last.
    pub(in crate::desk::phone) fn velocity(&self, time: f64) -> f32 {
        if time - self.sampled > SETTLE {
            0.0
        } else {
            self.tracker.velocity()
        }
    }

    /// A slow drag past `fraction` of `w`, or a flick along it at least
    /// `flick_min` points long, lifted at `time`.
    pub(in crate::desk::phone) fn commits(
        &self,
        dx: f32,
        w: f32,
        fraction: f32,
        flick_min: f32,
        time: f64,
    ) -> bool {
        let v = self.velocity(time);
        let flicked = v.abs() >= FLICK && v.signum() == dx.signum() && dx.abs() >= flick_min;
        // A flick back against the drag cancels it, however far it went.
        let reversed = v.abs() >= FLICK && v.signum() != dx.signum();
        flicked || (dx.abs() >= w * fraction && !reversed)
    }
}
