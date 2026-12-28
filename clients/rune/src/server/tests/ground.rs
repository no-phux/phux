//! The ground that a picture stands on.

use super::Phone;
use crate::grid;

/// The system turns light by itself, and nothing else comes with it.
#[test]
fn a_picture_follows_the_system_at_once() {
    let mut phone = Phone::showing("$ ");
    let ground = |phone: &Phone| {
        let pane = phone.rt.state.server().unwrap().pane.as_ref();
        grid::background(pane.unwrap().frame.as_ref().unwrap())
    };
    phone.rt.set_system_dark(true);
    phone.rt.frame(0.0);
    let dark = ground(&phone);
    phone.rt.set_system_dark(false);
    phone.rt.frame(0.016);
    assert_ne!(ground(&phone), dark);
    phone.rt.frame(0.016);
    phone.picture("turned-light");
}
