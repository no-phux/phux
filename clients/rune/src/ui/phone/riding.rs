//! What docks on the native host's system keyboard rides its edge: the
//! layout leaves the keyboard's settled room at once, and the key bar,
//! composer, find and notices are drawn where the keyboard actually is
//! each frame of its way ([`crate::desk::phone::ride`]).

use rune::{Color, Cx, El, col, el};

use crate::desk::Desk;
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
/// `system` is the room the system's bars and cutouts take around it,
/// `[top, right, bottom, left]`, painted with the same ground.
pub(super) fn room(
    phone_root: El,
    phone: &Phone,
    fill: Color,
    [top, right, bottom, left]: [f32; 4],
) -> El {
    let inset = phone.ride.inset();
    let room = el()
        .key("phone-room")
        .w_full()
        .h_full()
        .pt(top)
        .pr(right)
        .pb(inset.max(bottom))
        .pl(left);
    let covered = inset > 0.0 || [top, right, bottom, left].iter().any(|edge| *edge > 0.0);
    if covered { room.fill(fill) } else { room }.child(phone_root)
}

/// Under Rune's own host no native process reports the system keyboard:
/// the phone follows Rune's keyboard inset, where it settles and where it
/// is drawn, as the iOS host reports `UIKit`'s ([`crate::mobile::keyboard`]).
/// A keyboard the system lowers while the terminal still asks for one is
/// noted, for the terminal's wish to follow ([`Desk::phone_keyboard_dismissed`]).
/// Not when the phone turns: Android 15 takes the keyboard down for a frame
/// and brings it back at its new height.
pub(super) fn follow_system_keyboard(desk: &Desk, cx: &Cx<Desk>) {
    if !desk.rune_hosted() {
        return;
    }
    let phone = &desk.phone;
    let was_up = phone.ride.inset() > 0.0;
    let turned = phone.ride.turned(cx.window_size());
    let target = cx.keyboard_inset_target();
    phone.ride.follow(target, cx.keyboard_inset());
    let terminal_asks =
        desk.modal().is_none() && desk.active_composer().is_none() && desk.terminal_holds_ime();
    let lowered = was_up && phone.ride.inset() <= 0.0;
    if lowered && !turned && terminal_asks {
        phone.ride.note_dismissed();
    }
}

/// The system's bars and cutouts around the phone, `[top, right, bottom,
/// left]`: `UIKit` keeps the iOS host's surface inside its safe area, and
/// the desktop's phone has none; Rune's own host draws edge to edge.
pub(super) fn system_insets(desk: &Desk, cx: &Cx<Desk>) -> [f32; 4] {
    if desk.rune_hosted() {
        cx.safe_area()
    } else {
        [0.0; 4]
    }
}
