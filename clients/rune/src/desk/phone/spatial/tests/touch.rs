//! One finger on the terminal: a drag scrolls and coasts, a hold selects or
//! hands a program the drag, and a tap clicks. Timed by the app clock.

use super::*;
use phux_protocol::input::key::PhysicalKey;
use phux_protocol::input::mouse::{MouseAction, MouseButton};
use phux_protocol::wire::frame::FrameKind;
use rune::Runtime;

/// A point a few cells into the focused terminal's grid.
fn in_grid(rt: &Runtime<Desk>) -> (f32, f32) {
    let [x, y] = rt.state.connection.origins[&id(1)];
    (x + 30.0, y + 60.0)
}

fn offset(client: &phux_client_runtime::Client, rt: &Runtime<Desk>) -> u64 {
    let view = rt.state.connection.shown.as_ref().unwrap().view.unwrap();
    client.acquire_view(view).unwrap().scrollbar.offset
}

/// A finger down at `at`, dragged `dy` over two polls a frame apart, then
/// lifted at `lift` on the clock and timed by one more poll.
fn swipe(rt: &mut Runtime<Desk>, (x, y): (f32, f32), dy: f32, lift: f64) {
    touch(rt, Started, x, y);
    poll_at(rt, 1.0);
    touch(rt, Moved, x, y + dy / 2.0);
    poll_at(rt, 1.016);
    touch(rt, Moved, x, y + dy);
    poll_at(rt, 1.032);
    touch(rt, Ended, x, y + dy);
    poll_at(rt, lift);
}

/// As `swipe`, but the finger rests a second before it lifts at `lift`:
/// a lift's speed is the touches' own, so only a rest throws nothing.
fn swipe_and_rest(rt: &mut Runtime<Desk>, (x, y): (f32, f32), dy: f32, lift: f64) {
    touch(rt, Started, x, y);
    poll_at(rt, 1.0);
    touch(rt, Moved, x, y + dy / 2.0);
    poll_at(rt, 1.016);
    touch(rt, Moved, x, y + dy);
    poll_at(rt, 1.032);
    poll_at(rt, 2.032);
    touch(rt, Ended, x, y + dy);
    poll_at(rt, lift);
}

fn coasting(rt: &Runtime<Desk>) -> bool {
    rt.state.phone.as_ref().unwrap().fling.is_some()
}

fn mice(frames: &[FrameKind]) -> Vec<(MouseAction, MouseButton)> {
    frames
        .iter()
        .filter_map(|f| match f {
            FrameKind::InputMouse { event, .. } => Some((event.action, event.button)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_drag_scrolls_history_and_a_quick_lift_coasts_on_then_stops() {
    let (client, mut rt) = fixture(true);
    let tail = offset(&client, &rt);
    let at = in_grid(&rt);
    swipe(&mut rt, at, 80.0, 1.04);
    let lifted = offset(&client, &rt);
    assert!(lifted < tail, "a finger moving down reveals older rows");
    assert!(coasting(&rt), "a quick lift coasts");
    let mut clock = 1.04;
    while coasting(&rt) && clock < 6.0 {
        clock += 0.016;
        poll_at(&mut rt, clock);
    }
    assert!(!coasting(&rt), "friction or the top of history ends it");
    assert!(
        offset(&client, &rt) + 3 < lifted,
        "the coast carried on past the lift: {} after {lifted}",
        offset(&client, &rt)
    );
    assert!(rt.state.phone.as_ref().unwrap().touch.is_none());
    no_input(&client);
}

#[test]
fn a_rest_forgets_the_drags_speed_whatever_the_lift_adds() {
    let (client, mut rt) = fixture(true);
    let (x, y) = in_grid(&rt);
    touch(&mut rt, Started, x, y);
    poll_at(&mut rt, 1.0);
    touch(&mut rt, Moved, x, y + 40.0);
    poll_at(&mut rt, 1.016);
    touch(&mut rt, Moved, x, y + 80.0);
    poll_at(&mut rt, 1.032);
    // A second at rest, then the roll-off a lifting finger makes.
    poll_at(&mut rt, 2.0);
    touch(&mut rt, Moved, x, y + 82.0);
    touch(&mut rt, Ended, x, y + 82.0);
    poll_at(&mut rt, 2.016);
    assert!(!coasting(&rt));
    no_input(&client);
}

#[test]
fn a_touch_that_catches_a_coast_stops_it_and_is_not_a_tap() {
    let (client, mut rt) = fixture(true);
    rt.update(|d, _| d.phone.as_mut().unwrap().keyboard = false);
    let at = in_grid(&rt);
    swipe(&mut rt, at, 80.0, 1.04);
    assert!(coasting(&rt));
    touch(&mut rt, Started, at.0, at.1);
    assert!(!coasting(&rt));
    let caught = offset(&client, &rt);
    touch(&mut rt, Ended, at.0, at.1);
    poll_at(&mut rt, 1.2);
    assert_eq!(offset(&client, &rt), caught);
    assert!(
        !rt.state.phone.as_ref().unwrap().keyboard,
        "catching a coast is not a tap"
    );
    no_input(&client);
}

#[test]
fn a_drag_is_a_pagers_arrows_and_a_tracking_programs_wheel_never_its_button() {
    let (client, mut rt) = fixture(true);
    output(&client, 1, 1, b"\x1b[?1049h");
    poll(&mut rt);
    let at = in_grid(&rt);
    swipe(&mut rt, at, 60.0, 1.6);
    let frames = outbound(&client);
    assert!(frames.iter().any(
        |f| matches!(f, FrameKind::InputKey { event, .. } if event.key == PhysicalKey::ArrowUp)
    ));
    assert!(mice(&frames).is_empty());
    output(&client, 1, 2, b"\x1b[?1002h\x1b[?1006h");
    poll(&mut rt);
    let at = in_grid(&rt);
    swipe(&mut rt, at, 60.0, 1.6);
    let frames = outbound(&client);
    let sent = mice(&frames);
    assert!(!sent.is_empty());
    assert!(
        sent.iter()
            .all(|step| *step == (MouseAction::Press, MouseButton::Four)),
        "a plain drag scrolls the program: {sent:?}"
    );
    assert!(
        !frames
            .iter()
            .any(|f| matches!(f, FrameKind::InputKey { .. } | FrameKind::InputPaste { .. }))
    );
    assert_eq!(focus(&rt), id(1));
    assert_eq!(rt.state.phone.as_ref().unwrap().travel, [0.0; 2]);
}

/// Arrows recall old prompts in a chat TUI: they go only where the program
/// keeps DEC 1007 on and the person hasn't turned them off.
#[test]
fn a_drag_sends_no_arrows_once_1007_is_reset_or_the_setting_is_off() {
    let arrows = |frames: &[FrameKind]| {
        frames
            .iter()
            .filter(|f| matches!(f, FrameKind::InputKey { .. }))
            .count()
    };
    let (client, mut rt) = fixture(true);
    output(&client, 1, 1, b"\x1b[?1049h\x1b[?1007l");
    poll(&mut rt);
    let at = in_grid(&rt);
    swipe(&mut rt, at, 60.0, 1.6);
    assert_eq!(arrows(&outbound(&client)), 0, "1007 reset");

    output(&client, 1, 2, b"\x1b[?1007h");
    poll(&mut rt);
    rt.state.settings.wheel_arrows = false;
    swipe(&mut rt, at, 60.0, 1.6);
    assert_eq!(arrows(&outbound(&client)), 0, "setting off");

    rt.state.settings.wheel_arrows = true;
    swipe(&mut rt, at, 60.0, 1.6);
    assert!(arrows(&outbound(&client)) > 0, "both on: arrows as before");
}

#[test]
fn a_hold_selects_by_words_and_lifting_copies_the_selection() {
    use crate::desk::phone::haptics::Feedback;
    let (client, mut rt) = fixture(true);
    let (x, y) = in_grid(&rt);
    touch(&mut rt, Started, x, y);
    poll_at(&mut rt, 1.0);
    poll_at(&mut rt, 1.2);
    let view = rt.state.connection.shown.as_ref().unwrap().view.unwrap();
    let engine = client.engine().unwrap();
    assert!(
        engine.view_selection_text(view).is_err(),
        "not held long enough yet"
    );
    poll_at(&mut rt, 1.4);
    assert_eq!(
        crate::desk::phone::haptics::Feedback::taken(&mut rt),
        Some(Feedback::Hold)
    );
    let word = engine.view_selection_text(view).unwrap();
    assert!(
        !word.is_empty(),
        "the hold selects the word under the finger"
    );
    // A long stationary hold must keep the terminal's selection gesture,
    // not become a second, competing context-menu gesture.
    rt.frame(0.65);
    poll_at(&mut rt, 1.7);
    assert!(rt.state.pointer.menu.is_none());
    let tail = offset(&client, &rt);
    touch(&mut rt, Moved, x + 90.0, y + 17.0);
    touch(&mut rt, Ended, x + 90.0, y + 17.0);
    let selected = engine.view_selection_text(view).unwrap();
    assert!(selected.len() > word.len(), "the drag extended it");
    assert_eq!(offset(&client, &rt), tail, "a held finger does not scroll");
    let copied = rt.copy_request.take().expect("lifting copies");
    assert_eq!(copied.content().text().as_bytes(), selected.as_slice());
    assert_eq!(
        crate::desk::phone::haptics::Feedback::taken(&mut rt),
        Some(Feedback::Copied)
    );
    no_input(&client);
}

/// A hold on a URL selects the whole URL, scheme and all, wherever on it
/// the finger lands and across a soft wrap; a word stops at its colon
/// (phux-cf5ww.14).
#[test]
fn a_hold_on_a_url_selects_and_copies_it_with_its_scheme() {
    // On the URL's scheme, its host, and past a wrap at the grid's edge.
    for (n, row, col) in [(0, 0.5, 5.5), (1, 0.5, 14.5), (2, 1.5, 1.5)] {
        let (client, mut rt) = fixture(true);
        let view = rt.state.connection.shown.as_ref().unwrap().view.unwrap();
        let cols = usize::from(client.acquire_view(view).unwrap().cols);
        let lead = if n == 2 { cols - 10 } else { 4 };
        let pad = "x ".repeat(lead / 2);
        let line = format!("\x1b[2J\x1b[H{pad}https://phux.sh/a. now\r\n");
        output(&client, 1, 1, line.as_bytes());
        poll(&mut rt);
        let [x, y] = rt.state.connection.origins[&id(1)];
        let m = rt.state.metrics();
        let (x, y) = (x + col * m.cell_w, y + row * m.cell_h);
        let t = 1.0 + f64::from(n);
        poll_at(&mut rt, t);
        touch(&mut rt, Started, x, y);
        poll_at(&mut rt, t + 0.4);
        assert!(rt.copy_request.is_none(), "copy waits for lift");
        touch(&mut rt, Moved, x, y);
        touch(&mut rt, Ended, x, y);
        let selected = client.engine().unwrap().view_selection_text(view).unwrap();
        assert_eq!(
            String::from_utf8_lossy(&selected),
            "https://phux.sh/a",
            "case {n}"
        );
        let copied = rt.copy_request.take().expect("lifting copies");
        assert_eq!(copied.content().text(), "https://phux.sh/a");
        no_input(&client);
    }
}

#[test]
fn a_hold_hands_a_tracking_program_its_drag_unless_shift_is_latched() {
    let (client, mut rt) = fixture(true);
    rt.update(|d, _| d.phone.as_mut().unwrap().keyboard = true);
    settle_springs(&mut rt);
    output(&client, 1, 1, b"\x1b[?1002h\x1b[?1006h");
    poll(&mut rt);
    let (x, y) = in_grid(&rt);
    let hold_and_drag = |rt: &mut Runtime<Desk>, at: f64| {
        poll_at(rt, at);
        touch(rt, Started, x, y);
        poll_at(rt, at + 0.4);
        rt.frame(0.65);
        poll_at(rt, at + 0.7);
        assert!(rt.state.pointer.menu.is_none());
        touch(rt, Moved, x + 90.0, y + 17.0);
        touch(rt, Ended, x + 90.0, y + 17.0);
    };
    hold_and_drag(&mut rt, 1.0);
    let sent = mice(&outbound(&client));
    assert_eq!(sent.first(), Some(&(MouseAction::Press, MouseButton::Left)));
    assert!(sent.contains(&(MouseAction::Motion, MouseButton::Left)));
    assert_eq!(
        sent.last(),
        Some(&(MouseAction::Release, MouseButton::Left))
    );
    assert!(rt.copy_request.is_none());
    // Use the real reachable accessory action, not a manually set model bit.
    assert!(rt.accessibility_action("phone-latch-Shift", rune::a11y::Action::Click, None));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.phone.as_ref().unwrap().shift);
    hold_and_drag(&mut rt, 2.0);
    assert!(mice(&outbound(&client)).is_empty());
    assert!(rt.copy_request.take().is_some());
}

#[test]
fn reconnect_releases_selection_and_program_holds_once_without_copying() {
    for tracking in [false, true] {
        let (client, mut rt) = fixture(true);
        if tracking {
            output(&client, 1, 1, b"\x1b[?1002h\x1b[?1006h");
            poll(&mut rt);
        }
        let (x, y) = in_grid(&rt);
        touch(&mut rt, Started, x, y);
        poll_at(&mut rt, 1.0);
        poll_at(&mut rt, 1.4);
        let before = mice(&outbound(&client));
        if tracking {
            assert_eq!(before, [(MouseAction::Press, MouseButton::Left)]);
            assert!(rt.state.connection.mouse_capture.is_some());
        } else {
            assert!(before.is_empty());
            assert!(rt.state.pointer.held.is_some());
            assert_ne!(rt.state.connection.gesture, 0);
        }
        rt.update(|d, _| assert!(d.reopen_after_reconnect(&client)));
        assert!(rt.state.phone.as_ref().unwrap().touch.is_none());
        assert!(rt.state.connection.mouse_capture.is_none());
        assert!(rt.state.pointer.held.is_none());
        assert_eq!(rt.state.connection.gesture, 0);
        let released = mice(&outbound(&client));
        let expected = if tracking {
            vec![(MouseAction::Release, MouseButton::Left)]
        } else {
            vec![]
        };
        assert_eq!(released, expected);
        touch(&mut rt, Moved, x + 90.0, y + 17.0);
        touch(&mut rt, Ended, x + 90.0, y + 17.0);
        poll_at(&mut rt, 1.7);
        assert!(rt.copy_request.is_none(), "a cancelled hold copies nothing");
        no_input(&client);
    }
}

#[test]
fn a_tap_brings_the_keyboard_back_or_clicks_a_tracking_program() {
    let (client, mut rt) = fixture(true);
    rt.update(|d, _| d.phone.as_mut().unwrap().keyboard = false);
    let (x, y) = in_grid(&rt);
    touch(&mut rt, Started, x, y);
    touch(&mut rt, Ended, x, y);
    assert!(rt.state.phone.as_ref().unwrap().keyboard);
    no_input(&client);

    output(&client, 1, 1, b"\x1b[?1000h\x1b[?1006h");
    poll(&mut rt);
    rt.update(|d, _| d.phone.as_mut().unwrap().keyboard = false);
    no_input(&client);
    touch(&mut rt, Started, x, y);
    touch(&mut rt, Ended, x, y);
    let click: Vec<_> = outbound(&client)
        .into_iter()
        .map(|frame| {
            let FrameKind::InputMouse { terminal_id, event } = frame else {
                panic!("unexpected tracking tap effect: {frame:?}");
            };
            (terminal_id, event.action, event.button)
        })
        .collect();
    assert_eq!(
        click,
        [
            (id(1), MouseAction::Press, MouseButton::Left),
            (id(1), MouseAction::Release, MouseButton::Left)
        ]
    );
    assert!(
        !rt.state.phone.as_ref().unwrap().keyboard,
        "a click in a program is not a request to type"
    );
}

#[test]
fn a_hold_is_timed_from_the_touch_and_never_fires_for_a_finger_that_is_gone() {
    let (client, mut rt) = fixture(true);
    let (x, y) = in_grid(&rt);
    let held = |rt: &mut Runtime<Desk>| crate::desk::phone::haptics::Feedback::taken(rt);
    // The first poll after the touch is already past the hold.
    touch(&mut rt, Started, x, y);
    poll_at(&mut rt, 1.36);
    assert!(held(&mut rt).is_some());
    // Left mid-hold (the app resigned, a sheet took the pointer): the
    // selection ends where it was, and nothing is copied.
    rt.update(|d, _| d.phone_interrupted());
    assert_eq!(rt.state.connection.gesture, 0);
    assert!(rt.state.phone.as_ref().unwrap().touch.is_none());
    touch(&mut rt, Cancelled, x, y);
    assert!(rt.copy_request.is_none());

    // Its pane left the screen under a still finger: Rune drops the press
    // without a release, and the hold must not fire on the pane behind.
    poll_at(&mut rt, 2.0);
    touch(&mut rt, Started, x, y);
    rt.update(|d, _| d.focus_pane(&id(2)));
    poll_at(&mut rt, 2.5);
    assert_eq!(held(&mut rt), None);
    assert!(rt.state.phone.as_ref().unwrap().touch.is_none());
    assert_eq!(focus(&rt), id(2));
    no_input(&client);
}

#[test]
fn a_drag_from_the_grids_trailing_edge_scrolls_history_past_the_rail() {
    let (client, mut rt) = fixture(true);
    let (x, y) = in_grid(&rt);
    // Back into history, at rest before the lift, so nothing coasts.
    swipe_and_rest(&mut rt, (x, y), 80.0, 3.0);
    assert!(!coasting(&rt));
    let back = offset(&client, &rt);
    assert!(
        rt.find(&format!("rail-hit-{}", id(1))).is_some(),
        "scrolled back, the rail shows"
    );
    // The rail lies over the grid's last points. Near the track's top it is
    // well above the thumb, where a press on a desktop pages older.
    let [ox, oy] = rt.state.connection.origins[&id(1)];
    let [w, _] = rt.state.pane_area(&id(1)).unwrap();
    swipe(&mut rt, (ox + w - 3.0, oy + 10.0), -40.0, 5.0);
    let after = offset(&client, &rt);
    assert!(
        after > back,
        "a finger moving up from the edge shows newer rows: {back} -> {after}"
    );
    assert!(
        rt.state.connection.pointer.rail.is_none(),
        "a touch does not widen the rail"
    );
    no_input(&client);
}

#[test]
fn a_holds_lift_offers_paste_there_even_over_blank_cells() {
    let (_client, mut rt) = fixture(true);
    rt.state.native = Some(crate::mobile::Platform::test());
    let [left, top] = rt.state.connection.origins[&id(1)];
    // Far right of a blank row: nothing to copy, still somewhere to paste.
    let (x, y) = (left + 300.0, top + 400.0);
    touch(&mut rt, Started, x, y);
    poll_at(&mut rt, 1.0);
    poll_at(&mut rt, 1.4);
    touch(&mut rt, Ended, x, y);
    poll_at(&mut rt, 1.5);
    assert!(rt.copy_request.take().is_none(), "blank cells copy nothing");
    let [mx, my] = rt
        .state
        .native
        .as_ref()
        .unwrap()
        .paste_menu
        .expect("Paste offered");
    assert!(
        (mx - x).abs() < 1.0 && (my - y).abs() < 20.0,
        "at the lift: {mx},{my}"
    );
}

#[test]
fn the_find_field_leaves_a_hold_its_paste() {
    let (_client, mut rt) = fixture(true);
    rt.state.native = Some(crate::mobile::Platform::test());
    rt.update(|d, _| d.open_find());
    poll(&mut rt);
    assert_eq!(rt.state.modal(), Some(Modal::FindField));
    let (x, y) = in_grid(&rt);
    touch(&mut rt, Started, x, y);
    poll_at(&mut rt, 1.0);
    poll_at(&mut rt, 1.4);
    touch(&mut rt, Ended, x, y);
    let requests = crate::mobile::take_requests(&mut rt);
    assert!(requests["paste_menu"].is_array(), "{requests}");
    assert_eq!(requests["covered"], false, "the terminal is in plain view");
}

#[test]
fn a_paste_into_a_pane_read_back_in_history_returns_to_live() {
    let (client, mut rt) = fixture(true);
    let tail = offset(&client, &rt);
    let at = in_grid(&rt);
    swipe_and_rest(&mut rt, at, 120.0, 2.1);
    assert!(offset(&client, &rt) < tail, "read back in history");
    rt.update(|d, _| d.paste_from_host("echo hi"));
    poll(&mut rt);
    assert_eq!(offset(&client, &rt), tail, "the paste shows where it lands");
    let sent = format!("{:?}", outbound(&client));
    assert!(
        sent.contains("Paste(PasteEvent"),
        "a paste, which the server brackets for a program that asked"
    );
}
