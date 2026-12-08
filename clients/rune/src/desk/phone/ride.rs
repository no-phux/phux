//! The system keyboard as the native host reports it, so the key bar,
//! composer and notices ride its edge on its own curve. The layout takes
//! the keyboard's final height at once, so the terminal refits once a
//! show or hide; what docks on the keyboard is drawn where the keyboard
//! actually is, a live offset each frame, with no view run.

use rune::Live;

use crate::desk::Desk;

/// Under half a point is the same edge.
const SAME: f32 = 0.5;

/// The keyboard's overlap of the surface, settled and as drawn.
#[derive(Debug, Clone)]
pub struct Ride {
    /// The overlap the keyboard settles at: the room the layout leaves.
    inset: f32,
    /// How far what docks on the keyboard is drawn from where the layout
    /// put it: down while the keyboard rises, up while it falls.
    lag: Live<[f32; 2]>,
    /// The keyboard is still on its way all the way down: the key bar
    /// rides it out. A keyboard that only gets shorter while it stays up
    /// (letters after emoji, the predictive bar going) is not lowering:
    /// the dock stays in flow and the lag carries it.
    lowering: bool,
}

impl Default for Ride {
    fn default() -> Self {
        Self {
            inset: 0.0,
            lag: Live::new([0.0; 2]),
            lowering: false,
        }
    }
}

impl Ride {
    /// The room the layout leaves under the phone for the keyboard.
    pub const fn inset(&self) -> f32 {
        self.inset
    }

    /// The offset what docks on the keyboard binds.
    pub const fn lag(&self) -> &Live<[f32; 2]> {
        &self.lag
    }

    /// The keyboard is going down: what rode it up rides it down.
    pub const fn lowering(&self) -> bool {
        self.lowering
    }
}

impl Desk {
    /// The keyboard's overlap of the surface: `target` where it settles,
    /// `presented` where it is drawn this frame. True when the layout must
    /// change: only a new settled edge, or the keyboard starting or ending
    /// its way down, runs the view; each frame between moves the lag.
    pub fn phone_keyboard(&mut self, target: f32, presented: f32) -> bool {
        let Some(ride) = self.phone.as_mut().map(|phone| &mut phone.ride) else {
            return false;
        };
        let (target, presented) = (target.max(0.0), presented.max(0.0));
        // Only a keyboard going away rides the bar out over the terminal; a
        // shorter keyboard settles in flow, so the terminal refits once.
        let lowering = target < SAME && presented - target >= SAME;
        let changed = (target - ride.inset).abs() >= SAME || lowering != ride.lowering;
        if changed {
            ride.inset = target;
            ride.lowering = lowering;
        }
        ride.lag.snap([0.0, target - presented]);
        changed
    }
}

#[cfg(test)]
mod tests {
    use crate::desk::Desk;

    fn phone() -> Desk {
        crate::test_support::window().with_phone(true)
    }

    #[test]
    fn only_a_new_edge_or_a_turn_downwards_changes_the_layout() {
        let mut desk = phone();
        assert!(desk.phone_keyboard(336.0, 0.0), "a new edge");
        let ride = &desk.phone.as_ref().unwrap().ride;
        assert!((ride.inset() - 336.0).abs() < f32::EPSILON);
        assert!(ride.lag().get()[1] > 335.0 && !ride.lowering());
        assert!(!desk.phone_keyboard(336.0, 200.0), "on its way up");
        assert!(!desk.phone_keyboard(336.2, 336.0), "the same edge");
        assert!(desk.phone_keyboard(0.0, 336.0), "on its way down");
        assert!(desk.phone.as_ref().unwrap().ride.lowering());
        assert!(!desk.phone_keyboard(0.0, 100.0));
        assert!(desk.phone_keyboard(0.0, 0.0), "down");
        let ride = &desk.phone.as_ref().unwrap().ride;
        assert!(!ride.lowering() && ride.lag().get()[1].abs() < f32::EPSILON);
    }

    #[test]
    fn a_keyboard_getting_shorter_while_up_is_not_lowering() {
        let mut desk = phone();
        assert!(desk.phone_keyboard(380.0, 380.0));
        assert!(desk.phone_keyboard(336.0, 380.0), "a new edge");
        let ride = &desk.phone.as_ref().unwrap().ride;
        assert!(!ride.lowering(), "it stays up");
        assert!((ride.lag().get()[1] + 44.0).abs() < 0.01, "rides down");
        assert!(!desk.phone_keyboard(336.0, 350.0), "on its way");
        assert!(!desk.phone_keyboard(336.0, 336.0), "landed: no new layout");
    }
}
