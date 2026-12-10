//! A connected hardware keyboard does not imply the software keyboard is down.

use super::*;

mod behavior;

fn ground_point(rt: &Runtime<Desk>) -> [f32; 2] {
    let [left, top, _, height] = crate::test_support::drive::rect(rt, "phone-stage");
    // The terminal's leading padding is ground, not glyphs, controls or
    // the accessory's platform-dependent scroll cue.
    [left + crate::ui::PHONE_PAD / 2.0, top + height / 2.0]
}

fn keyboard_fixture(
    size: (u16, u16),
    scale: u16,
    light: bool,
    large: bool,
) -> (std::sync::Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = fixture();
    client
        .feed(phux_wire_fixtures::output(
            &phux_protocol::ids::ResourceId::local(1),
            1,
            if light {
                b"\x1b]10;#202124\x07\x1b]11;#f5f6f8\x07"
            } else {
                b"\x1b]10;#e2e3e8\x07\x1b]11;#141519\x07"
            },
        ))
        .unwrap();
    rt.set_viewport((f32::from(size.0), f32::from(size.1)), f32::from(scale));
    rt.set_system_reduced_motion(true);
    rt.update(|d, tx| {
        d.native = Some(crate::mobile::Platform::test());
        d.settings.theme = light.then(|| crate::theme::find("phux-light").unwrap());
        d.apply_theme();
        d.set_accessibility(
            true,
            if large {
                "UICTContentSizeCategoryAccessibilityXXXL"
            } else {
                "UICTContentSizeCategoryL"
            },
        );
        tx.instant();
    });
    settle_ticks(&mut rt);
    let view = rt.state.connection.shown.as_ref().unwrap().view.unwrap();
    let frame = client.acquire_view(view).expect("the shown fixture frame");
    assert_eq!(frame.last_seq, 1, "the palette output must be applied");
    let foreground = frame.colors.foreground;
    let background = frame.colors.background;
    assert_eq!(
        [foreground.r, foreground.g, foreground.b],
        if light {
            [0x20, 0x21, 0x24]
        } else {
            [0xe2, 0xe3, 0xe8]
        }
    );
    assert_eq!(
        [background.r, background.g, background.b],
        if light {
            [0xf5, 0xf6, 0xf8]
        } else {
            [0x14, 0x15, 0x19]
        }
    );
    assert!(frame.colors.has_foreground && frame.colors.has_background);
    (client, rt)
}

#[test]
fn a_software_keyboard_keeps_composer_available_with_hardware_attached() {
    let (client, mut rt) = keyboard_fixture((393, 852), 2, false, false);
    crate::mobile::set_hardware_keyboard(&mut rt, true);
    crate::mobile::keyboard(&mut rt, 372.0, 372.0);
    settle_ticks(&mut rt);
    assert!(
        rt.find("phone-accessory").is_some(),
        "the software keyboard still needs terminal controls"
    );
    let controls = crate::mobile::controls(&rt);
    let compose = controls
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "phone-compose")
        .expect("the composer is a real exported native control");
    assert_eq!(compose["enabled"], true);
    let rect = compose["rect"].as_array().unwrap();
    assert!(rect[2].as_f64().unwrap() >= 44.0 && rect[3].as_f64().unwrap() >= 44.0);
    assert!(crate::mobile::press(&mut rt, "phone-compose"));
    settle_ticks(&mut rt);
    assert!(rt.state.active_composer().is_some());
    assert!(crate::mobile::press(&mut rt, "phone-compose"));
    settle_ticks(&mut rt);
    assert!(rt.state.active_composer().is_none());
    no_terminal_input(&client);
}

#[test]
fn phone_native_keyboard_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for (size, scale, overlap) in [
        ((393, 852), 1, 372.0),
        ((320, 568), 1, 228.0),
        ((393, 852), 2, 372.0),
        ((320, 568), 2, 228.0),
    ] {
        for light in [false, true] {
            for large in [false, true] {
                let (client, mut rt) = keyboard_fixture(size, scale, light, large);
                for hardware in [false, true] {
                    for software in [false, true] {
                        crate::mobile::set_hardware_keyboard(&mut rt, hardware);
                        let edge = if software { overlap } else { 0.0 };
                        crate::mobile::keyboard(&mut rt, edge, edge);
                        settle_ticks(&mut rt);
                        let theme = if light { "light" } else { "dark" };
                        let text = if large { "ax5" } else { "standard" };
                        let name = format!(
                            "native-keyboard-{theme}-{text}-hardware-{hardware}-software-{software}-{}x{}-{scale}x",
                            size.0, size.1
                        );
                        let pixels = crate::test_support::server::paint_frame(
                            gpu,
                            &mut rt,
                            (f32::from(size.0), f32::from(size.1)),
                            f32::from(scale),
                            "navigation",
                            (
                                &name,
                                "Terminal with independent hardware presence and software keyboard overlap; opaque native controls, not a UIKit capture",
                            ),
                        );
                        let width = usize::from(size.0) * usize::from(scale);
                        let height = usize::from(size.1) * usize::from(scale);
                        let [x, y] = ground_point(&rt);
                        let x = crate::num::sat_usize(x * f32::from(scale));
                        let y = crate::num::sat_usize(y * f32::from(scale));
                        assert!(x < width && y < height);
                        let ground = (width * y + x) * 4;
                        assert_eq!(
                            pixels[ground] > 200,
                            light,
                            "{name}: terminal ground sample at ({x},{y}) is {:?}",
                            &pixels[ground..ground + 4]
                        );
                    }
                }
                no_terminal_input(&client);
            }
        }
    }
}
