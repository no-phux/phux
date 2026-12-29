//! The system keyboard as the native host reports it, so the key bar,
//! composer and notices ride its edge on its own curve. The layout takes
//! the keyboard's final height at once, so the terminal refits once a
//! show or hide; what docks on the keyboard is drawn where the keyboard
//! actually is, a live offset each frame, with no view run.
//!
//! Under Rune's own host ([`crate::mobile::HostKind::Rune`]) no native
//! process reports the keyboard: the view reads Rune's keyboard inset and
//! follows it ([`Ride::follow`]), so the edge lives in cells a `&Desk` can
//! move.

use std::cell::Cell;

use rune::Live;

use crate::desk::Desk;

/// Under half a point is the same edge.
const SAME: f32 = 0.5;

/// The keyboard's overlap of the surface, settled and as drawn.
#[derive(Debug, Clone)]
pub struct Ride {
    /// The overlap the keyboard settles at: the room the layout leaves.
    inset: Cell<f32>,
    /// How far what docks on the keyboard is drawn from where the layout
    /// put it: down while the keyboard rises, up while it falls.
    lag: Live<[f32; 2]>,
    /// The keyboard is still on its way all the way down: the key bar
    /// rides it out. A keyboard that only gets shorter while it stays up
    /// (letters after emoji, the predictive bar going) is not lowering:
    /// the dock stays in flow and the lag carries it.
    lowering: Cell<bool>,
    /// Rune's host: the system took its keyboard down while the terminal
    /// still asked for it (its own hide key, or Back eating the gesture).
    /// [`crate::mobile::rune_host`] hands the terminal's wish back.
    dismissed: Cell<bool>,
    /// Rune's host: the window's size when the keyboard was last followed.
    window: Cell<(f32, f32)>,
}

impl Default for Ride {
    fn default() -> Self {
        Self {
            inset: Cell::new(0.0),
            lag: Live::new([0.0; 2]),
            lowering: Cell::new(false),
            dismissed: Cell::new(false),
            window: Cell::new((0.0, 0.0)),
        }
    }
}

impl Ride {
    /// The room the layout leaves under the phone for the keyboard.
    pub const fn inset(&self) -> f32 {
        self.inset.get()
    }

    /// The offset what docks on the keyboard binds.
    pub const fn lag(&self) -> &Live<[f32; 2]> {
        &self.lag
    }

    /// The keyboard is going down: what rode it up rides it down.
    pub const fn lowering(&self) -> bool {
        self.lowering.get()
    }

    /// The keyboard's overlap: `target` where it settles, `presented`
    /// where it is drawn now. True when the settled edge or the way down
    /// changed, which the layout follows.
    pub fn follow(&self, target: f32, presented: f32) -> bool {
        // Android's slides end on a fraction of a point (0.38, then 0): that
        // is down already, or the edge would stay above the floor for good.
        let target = if target < SAME { 0.0 } else { target };
        let presented = presented.max(0.0);
        // Only a keyboard going away rides the bar out over the terminal; a
        // shorter keyboard settles in flow, so the terminal refits once.
        let lowering = target < SAME && presented - target >= SAME;
        let changed = (target - self.inset.get()).abs() >= SAME || lowering != self.lowering.get();
        if changed {
            self.inset.set(target);
            self.lowering.set(lowering);
        }
        self.lag.snap([0.0, target - presented]);
        changed
    }

    /// Whether the window changed size, as a turned phone's does, since the
    /// keyboard was last followed.
    pub(crate) fn turned(&self, window: (f32, f32)) -> bool {
        self.window.replace(window) != window
    }

    /// Note that the system lowered a keyboard the terminal still wanted.
    pub(crate) fn note_dismissed(&self) {
        self.dismissed.set(true);
    }

    /// Whether the system lowered the terminal's keyboard since last asked.
    pub(crate) const fn take_dismissed(&self) -> bool {
        self.dismissed.replace(false)
    }
}

impl Desk {
    /// The keyboard's overlap of the surface: `target` where it settles,
    /// `presented` where it is drawn this frame. True when the layout must
    /// change: only a new settled edge, or the keyboard starting or ending
    /// its way down, runs the view; each frame between moves the lag.
    pub fn phone_keyboard(&self, target: f32, presented: f32) -> bool {
        self.phone.ride.follow(target, presented)
    }
}

#[cfg(test)]
mod tests {
    use crate::desk::Desk;

    fn phone() -> Desk {
        crate::test_support::window()
    }

    #[test]
    fn only_a_new_edge_or_a_turn_downwards_changes_the_layout() {
        let desk = phone();
        assert!(desk.phone_keyboard(336.0, 0.0), "a new edge");
        let ride = &desk.phone.ride;
        assert!((ride.inset() - 336.0).abs() < f32::EPSILON);
        assert!(ride.lag().get()[1] > 335.0 && !ride.lowering());
        assert!(!desk.phone_keyboard(336.0, 200.0), "on its way up");
        assert!(!desk.phone_keyboard(336.2, 336.0), "the same edge");
        assert!(desk.phone_keyboard(0.0, 336.0), "on its way down");
        assert!(desk.phone.ride.lowering());
        assert!(!desk.phone_keyboard(0.0, 100.0));
        assert!(desk.phone_keyboard(0.0, 0.0), "down");
        let ride = &desk.phone.ride;
        assert!(!ride.lowering() && ride.lag().get()[1].abs() < f32::EPSILON);
    }

    #[test]
    fn a_keyboard_getting_shorter_while_up_is_not_lowering() {
        let desk = phone();
        assert!(desk.phone_keyboard(380.0, 380.0));
        assert!(desk.phone_keyboard(336.0, 380.0), "a new edge");
        let ride = &desk.phone.ride;
        assert!(!ride.lowering(), "it stays up");
        assert!((ride.lag().get()[1] + 44.0).abs() < 0.01, "rides down");
        assert!(!desk.phone_keyboard(336.0, 350.0), "on its way");
        assert!(!desk.phone_keyboard(336.0, 336.0), "landed: no new layout");
    }
}
