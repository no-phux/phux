//! Text size by pinch, as the 1.x view has it.

use rune::TouchPhase::{Ended, Moved, Started};

use super::{BUILD, Phone};
use crate::mobile::pinch;

impl Phone {
    fn text_width(&self) -> f32 {
        self.rt.presented("phone-canvas-zoom").expect("a block").0[2]
    }
}

#[test]
fn the_text_follows_a_pinch_and_has_its_size_on_the_lift() {
    let mut phone = Phone::showing(BUILD);
    let (rest, at) = (phone.text_width(), phone.rt.find("phone-canvas").unwrap());
    let size = phone.rt.state.settings.font_size;
    let mut to = |phase, scale| {
        pinch(&mut phone.rt, phase, scale, at.0, at.1);
        phone.rt.frame(1.0 / 120.0);
        (phone.text_width(), phone.rt.state.settings.font_size)
    };
    to(Started, 1.0);
    let (wide, still) = to(Moved, 1.5);
    assert!((wide / rest - 1.5).abs() < 0.01, "{wide} of {rest}");
    assert!((still - size).abs() < f32::EPSILON, "only the lift sets it");
    let (_, set) = to(Ended, 1.5);
    assert!((set - (size * 1.5).round()).abs() < f32::EPSILON, "{set}");
}
