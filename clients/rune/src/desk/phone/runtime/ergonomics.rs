//! The real phone tree, not a second keyboard layout model.
use super::*;
use crate::ui::element;

#[test]
fn ergonomics_pins_arrows_while_special_keys_scroll_and_honors_preferences() {
    let (_, mut rt) = fixture();
    rt.set_system_reduced_motion(true);
    settle_ticks(&mut rt);
    let pad = element(&rt, "phone-pad");
    let strip = element(&rt, "phone-strip");
    assert!(!pad.path.starts_with(&format!("{}/", strip.path)));
    assert!(pad.rect[2] >= 44.0 && pad.rect[3] >= 44.0);
    let before = pad.rect;
    rt.update(|_, tx| tx.scroll_to_instant("phone-strip", 100_000.0, 0.0));
    settle_ticks(&mut rt);
    assert_eq!(element(&rt, "phone-pad").rect, before);
    rt.update(|d, _| {
        d.toggle_pin_arrows();
        d.toggle_accessory_symbols();
        d.toggle_accessory_navigation();
    });
    settle_ticks(&mut rt);
    let strip = element(&rt, "phone-strip");
    assert!(
        element(&rt, "phone-pad")
            .path
            .starts_with(&format!("{}/", strip.path))
    );
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("phone-key-Pipe"))
    );
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("phone-key-Home"))
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("phone-key-Paste"))
    );
}

#[test]
fn ergonomics_canvas_dock_creates_a_pane_through_the_native_button() {
    let (client, mut rt) = fixture();
    rt.update(|d, _| {
        d.native = Some(crate::mobile::Platform::test());
        d.phone.as_mut().unwrap().keyboard = false;
    });
    settle_ticks(&mut rt);
    let _ = client.take_outbound();
    let before = rt.state.connection.pending_splits.len();
    assert!(crate::mobile::press(&mut rt, "phone-add"));
    settle_ticks(&mut rt);
    assert_eq!(rt.state.connection.pending_splits.len(), before + 1);
    assert!(
        client.take_outbound().iter().any(|bytes| {
            format!("{:?}", FrameKind::decode(bytes).unwrap().0).contains("Spawn")
        })
    );
}

#[test]
fn the_native_accessory_disappears_on_dismiss_and_returns_through_the_actions_menu() {
    let (_, mut rt) = fixture();
    rt.update(|d, _| d.native = Some(crate::mobile::Platform::test()));
    settle_ticks(&mut rt);
    let before = element(&rt, "phone-spatial-stage").rect[3];
    assert!(crate::mobile::press(&mut rt, "phone-keyboard-toggle"));
    settle_ticks(&mut rt);
    assert!(!rt.state.phone_keyboard_visible());
    assert!(rt.find("phone-accessory").is_none());
    assert!(element(&rt, "phone-spatial-stage").rect[3] >= before);
    assert!(crate::mobile::press(&mut rt, "phone-more"));
    settle_ticks(&mut rt);
    assert!(crate::mobile::press(&mut rt, "phone-show-keyboard"));
    settle_ticks(&mut rt);
    assert!(rt.state.phone_keyboard_visible());
    assert!(rt.find("phone-accessory").is_some());
    assert!(rt.state.phone_page().is_none());

    assert!(crate::mobile::press(&mut rt, "phone-keyboard-toggle"));
    settle_ticks(&mut rt);
    let [x, y, w, h] = element(&rt, "phone-spatial-stage").rect;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    crate::mobile::touch(&mut rt, u64::MAX, rune::TouchPhase::Started, x, y, 1.0);
    crate::mobile::touch(&mut rt, u64::MAX, rune::TouchPhase::Ended, x, y, 1.01);
    settle_ticks(&mut rt);
    assert!(
        rt.state.phone_keyboard_visible(),
        "a canvas tap restores input"
    );
    let input = crate::desk::native_input::Bridge::default().snapshot(&rt);
    assert_eq!(input.kind, "terminal");
    assert!(input.wanted, "UIKit is asked to open the terminal keyboard");
}

/// The strip beside + raises the keyboard in one tap, and gives its room
/// back to the terminal while it is up.
#[test]
fn the_bottom_strip_raises_the_keyboard_beside_new_pane() {
    let (client, mut rt) = fixture();
    rt.update(|d, _| d.native = Some(crate::mobile::Platform::test()));
    settle_ticks(&mut rt);
    assert!(rt.find("phone-keyboard-show").is_none(), "already up");
    assert!(crate::mobile::press(&mut rt, "phone-keyboard-toggle"));
    settle_ticks(&mut rt);
    let add = element(&rt, "phone-add").rect;
    let show = element(&rt, "phone-keyboard-show").rect;
    assert!(show[2] >= 44.0 && show[3] >= 44.0);
    assert!(show[0] >= add[0] + add[2], "beside +, never over it");
    assert!((show[1] - add[1]).abs() < 1.0, "on its row");

    let _ = client.take_outbound();
    assert!(crate::mobile::press(&mut rt, "phone-keyboard-show"));
    settle_ticks(&mut rt);
    assert!(rt.state.phone_keyboard_visible());
    assert!(rt.find("phone-keyboard-show").is_none());
    let input = crate::desk::native_input::Bridge::default().snapshot(&rt);
    assert_eq!(input.kind, "terminal");
    assert!(input.wanted, "the system is asked for its keyboard");
    no_terminal_input(&client);
}

#[test]
fn actions_can_show_the_keyboard_when_terminal_input_is_already_requested() {
    let (client, mut rt) = fixture();
    rt.update(|d, _| d.native = Some(crate::mobile::Platform::test()));
    settle_ticks(&mut rt);
    assert!(rt.state.phone_keyboard_visible());
    let mut bridge = crate::desk::native_input::Bridge::default();
    let terminal = bridge.snapshot(&rt);
    assert_eq!(terminal.kind, "terminal");
    assert!(terminal.wanted);

    let _ = client.take_outbound();
    assert!(crate::mobile::press(&mut rt, "phone-more"));
    settle_ticks(&mut rt);
    assert!(!bridge.snapshot(&rt).wanted);
    assert!(crate::mobile::press(&mut rt, "phone-show-keyboard"));
    settle_ticks(&mut rt);

    let reopened = bridge.snapshot(&rt);
    assert_eq!(reopened.kind, "terminal");
    assert!(reopened.wanted);
    assert_ne!(reopened.token, terminal.token);
    assert!(rt.state.phone_page().is_none());
    no_terminal_input(&client);
}

#[test]
fn ergonomics_close_actions_without_targets_are_inert_and_do_not_dismiss_the_page() {
    let (_, mut rt) = fixture();
    rt.update(|d, _| {
        d.connection.client = None;
        d.connection.tabs.list.clear();
        d.open_phone_actions();
    });
    settle_ticks(&mut rt);
    for key in ["phone-action-CloseTab", "phone-action-CloseSession"] {
        assert!(element(&rt, key).inert);
        assert!(!rt.accessibility_action(key, rune::a11y::Action::Click, None));
    }
    assert_eq!(
        rt.state.phone_page(),
        Some(crate::desk::phone::navigation::Page::Actions)
    );
}

#[test]
fn ergonomics_preferences_are_searchable_and_toggle_from_phone_settings() {
    use rune::a11y::Action;
    let (_, mut rt) = fixture();
    rt.update(|d, _| {
        d.settings_open = true;
        d.settings_category(crate::desk::SettingsCategory::Terminal);
    });
    settle_ticks(&mut rt);
    assert!(rt.accessibility_action("set-pin-arrows", Action::Click, None));
    settle_ticks(&mut rt);
    assert!(!rt.state.settings.pin_arrows);
    assert!(rt.accessibility_action("set-accessory-symbols", Action::Click, None));
    settle_ticks(&mut rt);
    assert!(!rt.state.settings.accessory_symbols);
    assert!(rt.accessibility_action("set-accessory-navigation", Action::Click, None));
    settle_ticks(&mut rt);
    assert!(!rt.state.settings.accessory_navigation);
}

/// Ticks the phone's clockwork for `n` 60 Hz frames: the strip's furthest
/// scroll and whether the pad's finger showed.
fn lesson_frames(rt: &mut Runtime<Desk>, n: u32) -> (f32, bool) {
    let (mut scrolled, mut finger) = (0.0_f32, false);
    for _ in 0..n {
        rt.update(|d, tx| {
            d.phone_touch_tick(tx);
        });
        rt.frame(crate::test_support::drive::TICK);
        scrolled = scrolled.max(element(rt, "phone-key-Escape").scrolled[0].abs());
        finger |= rt.state.phone.as_ref().unwrap().lessons.shown.get() > 0.5;
    }
    (scrolled, finger)
}

#[test]
fn accessory_lessons_nudge_the_strip_show_the_pad_and_replay_on_a_tap() {
    let (_, mut rt) = fixture();
    settle_ticks(&mut rt);
    let (scrolled, finger) = lesson_frames(&mut rt, 400);
    assert!(scrolled > 20.0, "the strip nudges: {scrolled}");
    assert!(finger, "the pad's finger shows");
    assert_eq!(
        element(&rt, "phone-key-Escape").scrolled[0],
        0.0,
        "and comes back"
    );
    assert!(rt.state.phone.as_ref().unwrap().lessons.shown.get() < 0.5);
    assert_eq!(rt.state.prefs.get::<u32>("accessory_lessons"), Some(1));
    tap(&mut rt, "phone-pad", 10.0);
    assert!(lesson_frames(&mut rt, 30).1, "a tap on the pad replays it");
}

#[test]
fn accessory_lessons_stop_after_the_first_launches() {
    let (_, mut rt) = fixture();
    let _ = rt.state.prefs.set("accessory_lessons", &3_u32);
    settle_ticks(&mut rt);
    assert_eq!(lesson_frames(&mut rt, 300), (0.0, false));
}

#[test]
fn tapping_the_pad_teaches_without_typing_and_a_round_trip_drag_stops_the_lesson() {
    use phux_protocol::input::key::PhysicalKey::{ArrowLeft, ArrowRight};
    use rune::TouchPhase::{Ended, Moved, Started};

    let (client, mut rt) = fixture();
    settle_ticks(&mut rt);
    crate::test_support::assert_no_typing(&client);
    tap(&mut rt, "phone-pad", 1.0);
    crate::test_support::assert_no_input(&client);
    let frame = rt.elements();
    for key in ["phone-pad-finger", "phone-pad-caption"] {
        let item = crate::test_support::ui_cycle::in_frame(&frame, key);
        assert!(item.inert && !item.exiting, "{key}");
    }

    // One slow step each way. Lifting back at the origin must not count as a tap.
    let (x, y) = rt.find("phone-pad").unwrap();
    for (phase, dx, at) in [
        (Started, 0.0, 2.0),
        (Moved, 16.0, 2.2),
        (Moved, 0.0, 2.4),
        (Ended, 0.0, 2.6),
    ] {
        rt.touch(2, phase, x + dx, y, at);
        rt.frame(0.2);
    }
    let keys: Vec<_> = crate::test_support::sent(&client)
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::InputKey { event, .. } => Some(event.key),
            FrameKind::ResizeTerminal { .. } => None,
            other => panic!("unexpected pad effect: {other:?}"),
        })
        .collect();
    assert_eq!(keys, [ArrowRight, ArrowLeft]);
    assert!(!rt.touching());
    assert!(!rt.state.phone.as_ref().unwrap().lessons.playing());
    assert!(crate::test_support::ui_cycle::keys(rt.elements(), "phone-pad-").is_empty());
}
