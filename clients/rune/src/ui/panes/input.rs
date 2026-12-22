//! A terminal card's input: the pointer, the wheel, a trackpad's gestures
//! and drops, each handed to the desk in the grid's own points.

use phux_protocol::ids::ResourceId;
use rune::{El, Phase, PointerButton};

use super::terminal_padding;
use crate::desk::Desk;
use crate::desk::mouse::Press;
use crate::ui::overlay;

/// Only terminal cards install terminal mouse, drop, and history handlers.
pub(super) fn terminal_input(host: El, desk: &Desk, id: &ResourceId) -> El {
    if desk.phone.is_some() && !desk.phone_touches(id) {
        return host.inert();
    }
    let (wheel, press, moved, left, dropped, menu) = (
        id.clone(),
        id.clone(),
        id.clone(),
        id.clone(),
        id.clone(),
        id.clone(),
    );
    let (pinched, tapped) = (id.clone(), id.clone());
    let pad = terminal_padding(desk);
    let linked = desk.pointer.hover.as_ref().is_some_and(|(t, _)| t == id);
    host.cursor(if linked {
        rune::Cursor::Pointer
    } else {
        rune::Cursor::Text
    })
    .on_pointer_move_local(move |d: &mut Desk, event, tx| {
        // A finger carrying the page, the drawer or the canvas is theirs
        // (`phone/touch.rs`): it hovers nothing, and runs no view.
        if d.phone_finger_carries() {
            return tx.live_only();
        }
        let y = event.y - pad + d.glide_points(&moved);
        d.hover(&moved, event.x - pad, y, tx.mods());
    })
    .on_drop_files(move |d: &mut Desk, paths, _| d.drop_files(&dropped, paths))
    .pointer_buttons([
        PointerButton::Middle,
        PointerButton::Back,
        PointerButton::Forward,
    ])
    .on_secondary_press_local(move |d: &mut Desk, event, tx| {
        let at = Press {
            phase: Phase::Down,
            x: event.x - pad,
            y: event.y - pad + d.glide_points(&menu),
            clicks: 1,
            mods: tx.mods(),
            button: PointerButton::Secondary,
        };
        tx.blur();
        d.secondary_press(&menu, at, event.window());
    })
    .on_hover_change(move |d: &mut Desk, inside, _| {
        if !inside {
            d.pointer_left(&left);
        }
    })
    .on_wheel(move |d: &mut Desk, event, tx| {
        let at = (event.x - pad, event.y - pad);
        d.swipe(&wheel, at.0, &event);
        // A notch is a wheel's, whatever the platform calls its deltas.
        if event.precise && !event.notch {
            let history = overlay::in_history(d, &wheel);
            d.wheel_by(&wheel, at, event.dy, event.mods, true);
            // A trackpad's moved delta snaps layout commits by default;
            // the scroll rail and the way back to live still come and go
            // on their own fades.
            if history != overlay::in_history(d, &wheel) {
                tx.animated();
            }
        } else {
            d.wheel_notch(&wheel, at, event.dy, event.mods);
            d.wake_ease(tx);
        }
        true
    })
    .on_magnify(move |d: &mut Desk, event, tx| d.magnify_tx(&pinched, event, tx))
    .on_smart_magnify(move |d: &mut Desk, _, _, _| d.smart_magnify(&tapped))
    // The terminal owns the entire gesture, including stationary word holds.
    // Rune must neither add touch slop nor turn its lift into a context menu.
    .touch_drags_at_once()
    .on_drag(move |d: &mut Desk, drag, tx| terminal_drag(d, &press, drag, tx))
}

fn terminal_drag(d: &mut Desk, terminal: &ResourceId, drag: &rune::Drag, tx: &mut rune::Tx) {
    // An explicit terminal gesture returns keyboard ownership to the pane,
    // including after a question retired focus to its non-editing host.
    if drag.phase == Phase::Down {
        tx.blur();
    }
    // A click, not a drag, closes a pane whose program exited.
    let still = (drag.x - drag.start_x).abs() + (drag.y - drag.start_y).abs() < 4.0;
    if drag.phase == Phase::Up
        && !drag.cancelled()
        && still
        && tx.button() == PointerButton::Primary
        && d.close_exited(terminal)
    {
        return;
    }
    // Drag points include the padding; the grid starts inside it.
    let pad = terminal_padding(d);
    let y = drag.y - pad + d.glide_points(terminal);
    let (x, mods) = (drag.x - pad, tx.mods());
    // A phone's finger scrolls, holds to select and taps (`phone/touch.rs`).
    if d.phone.is_some() && tx.button() == PointerButton::Primary {
        let step = Press {
            phase: drag.phase,
            x,
            y,
            clicks: drag.clicks,
            mods,
            button: PointerButton::Primary,
        };
        return d.phone_touch(terminal, &step, drag, tx);
    }
    // Only the primary button opens links; the rest are the program's.
    let cmd = mods.cmd && tx.button() == PointerButton::Primary;
    // A phone opens links by its finger's tap alone: any other button
    // there is the program's, press and release both.
    if d.phone.is_some() || !d.press_link(terminal, drag.phase, x, y, cmd, tx) {
        let step = Press {
            phase: drag.phase,
            x,
            y,
            clicks: drag.clicks,
            mods,
            button: tx.button(),
        };
        // A cancelled gesture still releases the program's mouse, but
        // copies nothing.
        d.pointer(terminal, &step, tx);
        if drag.phase == Phase::Up && !drag.cancelled() {
            d.selection_done(tx);
        }
    }
}
