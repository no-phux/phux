//! Independent keyboard signals, transitions and field ownership.

use super::*;
use crate::desk::native_input::{Action, Bridge, Operation};
use serde_json::json;

fn exports(rt: &Runtime<Desk>, id: &str) -> bool {
    crate::mobile::controls(rt)
        .as_array()
        .unwrap()
        .iter()
        .any(|control| control["id"] == id && control["enabled"] == true)
}

#[test]
fn the_ground_sample_is_in_the_terminal_not_its_accessory() {
    let (_client, mut rt) = keyboard_fixture((393, 852), 2, true, false);
    crate::mobile::keyboard(&mut rt, 0.0, 0.0);
    settle_ticks(&mut rt);
    let [x, y] = ground_point(&rt);
    let [left, top, width, height] = crate::test_support::drive::rect(&rt, "phone-stage");
    assert!(
        x >= left && x < left + width && y >= top && y < top + height,
        "ground sample ({x},{y}) must be inside the terminal stage, not the accessory"
    );
}

#[test]
fn a_hardware_shortcuts_strip_does_not_take_a_second_row() {
    let (_client, mut rt) = keyboard_fixture((393, 852), 2, true, false);
    crate::mobile::set_hardware_keyboard(&mut rt, true);
    for (overlap, accessory) in [(0.0, false), (52.0, false), (119.0, false), (120.0, true)] {
        crate::mobile::keyboard(&mut rt, overlap, overlap);
        settle_ticks(&mut rt);
        assert_eq!(
            rt.find("phone-accessory").is_some(),
            accessory,
            "hardware-keyboard overlap {overlap}"
        );
        assert_eq!(exports(&rt, "phone-compose"), accessory);
    }
}

#[test]
fn hardware_presence_and_software_overlap_are_independent() {
    let (client, mut rt) = keyboard_fixture((393, 852), 2, false, false);
    for (hardware, overlap, visible) in [
        (false, 0.0, true),
        (false, 372.0, true),
        (true, 0.0, false),
        (true, 372.0, true),
    ] {
        crate::mobile::set_hardware_keyboard(&mut rt, hardware);
        crate::mobile::keyboard(&mut rt, overlap, overlap);
        settle_ticks(&mut rt);
        assert_eq!(rt.find("phone-accessory").is_some(), visible);
        assert_eq!(exports(&rt, "phone-compose"), visible);
        let report = crate::mobile::report(&rt, 1, "");
        assert_eq!(report["hardware_keyboard"], hardware);
        assert_eq!(report["keyboard_overlap"], json!(overlap));
        assert_eq!(report["accessory_present"], visible);
        assert_eq!(report["composer_owner_present"], true);
    }
    no_terminal_input(&client);
}

#[test]
fn hardware_typing_keeps_the_accessory_until_the_software_keyboard_is_down() {
    let (client, mut rt) = keyboard_fixture((393, 852), 2, false, false);
    crate::mobile::set_hardware_keyboard(&mut rt, true);
    for (target, presented, visible) in [
        (372.0, 0.0, true),
        (372.0, 372.0, true),
        (0.0, 200.0, true),
        (0.0, 0.0, false),
        (372.0, 372.0, true),
    ] {
        crate::mobile::keyboard(&mut rt, target, presented);
        settle_ticks(&mut rt);
        assert_eq!(rt.find("phone-accessory").is_some(), visible);
    }
    no_terminal_input(&client);
}

#[test]
fn hardware_and_software_keyboards_keep_settings_input_in_its_field() {
    let (client, mut rt) = keyboard_fixture((393, 852), 2, false, false);
    crate::mobile::set_hardware_keyboard(&mut rt, true);
    crate::mobile::keyboard(&mut rt, 372.0, 372.0);
    rt.update(|d, tx| {
        d.settings_open = true;
        d.focus_settings_search();
        tx.instant();
    });
    settle_ticks(&mut rt);
    assert!(rt.find("phone-native-done").is_some());
    assert!(!exports(&rt, "phone-compose"));
    let mut bridge = Bridge::default();
    let field = bridge.snapshot(&rt);
    assert_eq!(field.kind, "field");
    assert!(
        bridge
            .apply(
                &mut rt,
                Operation {
                    token: field.token,
                    revision: field.revision,
                    action: Action::Replace {
                        expected: field.text,
                        text: "theme".into(),
                        anchor: 5,
                        focus: 5,
                    },
                },
            )
            .unwrap()
    );
    settle_ticks(&mut rt);
    assert_eq!(rt.state.settings_ui.query.text, "theme");
    tap(&mut rt, "phone-native-done", 1.0);
    settle_ticks(&mut rt);
    assert!(!rt.state.settings_search_focused());
    assert!(rt.find("phone-accessory").is_none());
    no_terminal_input(&client);
}

#[test]
fn a_modal_never_reports_or_exports_a_terminal_composer_owner() {
    let (client, mut rt) = keyboard_fixture((393, 852), 2, false, false);
    crate::mobile::set_hardware_keyboard(&mut rt, true);
    crate::mobile::keyboard(&mut rt, 372.0, 372.0);
    for open in [
        Desk::open_phone_sessions,
        Desk::open_phone_actions,
        Desk::toggle_news,
    ] {
        rt.update(|d, tx| {
            d.close_phone_navigation();
            d.close_news();
            open(d);
            tx.instant();
        });
        settle_ticks(&mut rt);
        assert!(!exports(&rt, "phone-compose"));
        assert_eq!(
            crate::mobile::report(&rt, 1, "")["composer_owner_present"],
            false
        );
    }
    no_terminal_input(&client);
}
