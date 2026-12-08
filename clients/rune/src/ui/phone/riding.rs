//! What docks on the native host's system keyboard rides its edge: the
//! layout leaves the keyboard's settled room at once, and the key bar,
//! composer, find and notices are drawn where the keyboard actually is
//! each frame of its way ([`crate::desk::phone::ride`]).

use rune::{Color, El, col, el};

use crate::desk::phone::Phone;

/// Drawn on the keyboard's edge as it moves, not where the layout put it.
pub(super) fn ride(e: El, phone: &Phone) -> El {
    e.live_offset(phone.ride.lag())
}

/// The dock: under the terminal in the layout, or, riding a lowering
/// keyboard out, over it, so the terminal keeps the room it just took.
pub(super) fn dock(phone: &Phone) -> El {
    let dock = col().key("phone-dock");
    let dock = if phone.ride.lowering() {
        dock.pin(Some(0.0), None, Some(0.0), Some(0.0))
    } else {
        dock.w_full()
    };
    ride(dock, phone)
}

/// The phone over the keyboard's settled room, which the native host's
/// surface still covers: what rides the keyboard crosses the ground there.
pub(super) fn room(phone_root: El, phone: &Phone, fill: Color) -> El {
    let inset = phone.ride.inset();
    let room = el().key("phone-room").w_full().h_full().pb(inset);
    if inset > 0.0 { room.fill(fill) } else { room }.child(phone_root)
}
