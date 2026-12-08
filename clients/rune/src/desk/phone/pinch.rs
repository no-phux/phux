//! Text size by pinch, as a phone zooms: the terminal follows the fingers
//! continuously, scaled about where they landed, ticking as each size it
//! would land on passes; on the lift the text size steps once, to the
//! size nearest the pinch, and the reflowed text settles under the
//! fingers. Nothing relays out or refits until then. A cancelled pinch
//! springs back and changes nothing.

use rune::{Live, TouchPhase, Tx};

use super::haptics::Feedback;
use crate::desk::Desk;
use crate::grid::{MAX_FONT_SIZE, MIN_FONT_SIZE};

/// The live values the terminal's canvas binds, and the pinch in flight.
#[derive(Debug, Clone)]
pub struct Pinch {
    /// The canvas's scale about its centre.
    pub scale: Live<f32>,
    /// The offset that keeps where the fingers landed under them.
    pub shift: Live<[f32; 2]>,
    gesture: Option<Gesture>,
    /// Polls until the lift's leftover scale springs home: the first
    /// frame draws it, the next lets it go.
    settle: u8,
}

impl Default for Pinch {
    fn default() -> Self {
        Self {
            scale: Live::new(1.0),
            shift: Live::new([0.0; 2]),
            gesture: None,
            settle: 0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Gesture {
    /// The text size when the fingers landed.
    size: f32,
    /// Where they landed, and the canvas's centre then.
    focus: [f32; 2],
    centre: [f32; 2],
    /// The size the pinch would land on, as last ticked.
    lands: f32,
}

impl Gesture {
    /// The text size a pinch to `scale` lands on: a whole point, in range.
    fn lands(&self, scale: f32) -> f32 {
        (self.size * scale)
            .round()
            .clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
    }

    /// The scale the text can reach from here, either way.
    fn reach(&self, scale: f32) -> f32 {
        scale.clamp(MIN_FONT_SIZE / self.size, MAX_FONT_SIZE / self.size)
    }

    /// The canvas drawn at `scale` about the focus.
    fn draw(&self, pinch: &Pinch, scale: f32) {
        let [fx, fy] = self.focus;
        let [cx, cy] = self.centre;
        pinch.scale.snap(scale);
        pinch
            .shift
            .snap([(fx - cx) * (1.0 - scale), (fy - cy) * (1.0 - scale)]);
    }
}

impl Desk {
    /// The host's pinch: `scale` since the fingers landed at `focus`, over
    /// a canvas centred at `centre` when they did. True when the view must
    /// run: only the lift changes more than the canvas's live values.
    pub fn phone_pinch(
        &mut self,
        phase: TouchPhase,
        scale: f32,
        focus: [f32; 2],
        centre: [f32; 2],
        tx: &mut Tx,
    ) -> bool {
        let size = self.settings.font_size;
        let Some(phone) = self.phone.as_mut() else {
            return false;
        };
        let pinch = &mut phone.pinch;
        if phase == TouchPhase::Started {
            pinch.settle = 0;
            pinch.gesture = Some(Gesture {
                size,
                focus,
                centre,
                lands: size,
            });
        }
        let Some(mut gesture) = pinch.gesture else {
            return false;
        };
        let scale = gesture.reach(if scale.is_finite() { scale } else { 1.0 });
        match phase {
            TouchPhase::Started | TouchPhase::Moved => {
                gesture.draw(pinch, scale);
                let lands = gesture.lands(scale);
                #[expect(clippy::float_cmp, reason = "both are whole points")]
                let stepped = lands != gesture.lands;
                gesture.lands = lands;
                pinch.gesture = Some(gesture);
                if stepped {
                    self.phone_feedback(Feedback::Step, tx);
                }
                false
            }
            TouchPhase::Ended => {
                pinch.gesture = None;
                let lands = gesture.lands(scale);
                // The text at its new size, drawn at what is left of the
                // pinch, so nothing jumps; it springs home next frame.
                gesture.draw(pinch, scale * gesture.size / lands);
                pinch.settle = 2;
                #[expect(clippy::float_cmp, reason = "both are whole points")]
                if lands != gesture.size {
                    self.zoom(Some(lands));
                }
                true
            }
            TouchPhase::Cancelled => {
                pinch.gesture = None;
                pinch.scale.set(1.0);
                pinch.shift.set([0.0; 2]);
                false
            }
        }
    }

    /// A poll: once a lifted pinch's leftover scale has been drawn, it
    /// springs home.
    pub(super) fn settle_pinch(&mut self, tx: &mut Tx) {
        let Some(pinch) = self.phone.as_mut().map(|p| &mut p.pinch) else {
            return;
        };
        match pinch.settle {
            0 => {}
            1 => {
                pinch.settle = 0;
                pinch.scale.set(1.0);
                pinch.shift.set([0.0; 2]);
            }
            _ => {
                pinch.settle -= 1;
                tx.wake_after(std::time::Duration::ZERO);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pinch_lands_on_a_whole_size_within_the_range() {
        let g = Gesture {
            size: 13.0,
            focus: [0.0; 2],
            centre: [0.0; 2],
            lands: 13.0,
        };
        assert!((g.lands(1.5) - 20.0).abs() < f32::EPSILON, "19.5 rounds up");
        assert!((g.lands(1.02) - 13.0).abs() < f32::EPSILON);
        assert!((g.lands(10.0) - MAX_FONT_SIZE).abs() < f32::EPSILON);
        assert!((g.reach(0.1) - MIN_FONT_SIZE / 13.0).abs() < f32::EPSILON);
    }
}
