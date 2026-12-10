//! The machines sheet's semantics: swatches are a radio group of focusable
//! radios, rows and their actions are Tab stops.

use rune::{Env, Runtime};

use crate::desk::Desk;
use crate::machines::LOCAL;
use crate::test_support::drive::settle_animations;

fn sheet(dark: bool) -> Runtime<Desk> {
    let mut desk = crate::test_support::window();
    desk.machines.open = true;
    desk.machines.picking = Some(LOCAL.to_owned());
    let mut rt =
        crate::test_support::runtime(desk, crate::ui::view, (1100.0, 720.0), Env::new(dark, 1.0));
    rt.set_srgb_blend(true);
    rt.frame(0.0);
    rt.frame(1.0);
    rt
}

#[test]
fn swatches_are_a_radio_group_of_focusable_radios() {
    let mut rt = sheet(false);
    rt.update(|d, _| d.machines.field.replace_text("builder@mini"));
    settle_animations(&mut rt);
    let swatch = format!(
        "machine-swatch-{LOCAL}-{}",
        phux_config_core::host_color::PALETTE[0].0
    );
    for key in [
        swatch.as_str(),
        &format!("machine-swatch-{LOCAL}-auto"),
        &format!("machine-color-{LOCAL}"),
        &format!("machine-works-{LOCAL}"),
        &format!("machine-{LOCAL}"),
        "machine-add",
    ] {
        assert!(
            crate::ui::element(&rt, key).focusable,
            "{key} is a Tab stop"
        );
    }
    let json = rt.accessibility_json().to_string();
    assert!(
        json.contains("\"radio-group\""),
        "the swatches are one group"
    );
    assert!(json.contains("\"radio-button\""), "each swatch is a radio");
}

/// The sheet paints in both modes.
#[test]
fn machines_sheet_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for dark in [false, true] {
        let mut rt = sheet(dark);
        let pixels = crate::ui::offscreen_as_app(gpu, &mut rt, (1100, 720));
        assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[0] != p[1]));
        let name = format!("machines-{}", if dark { "dark" } else { "light" });
        crate::test_support::snap::frame("settings", &name, &rt, (1100, 720), &pixels, &name);
    }
}

mod behavior;
mod checklist;
mod grouping;
mod retry;
mod setup;

fn fixture(size: (u32, u32), phone: bool, dark: bool, scale: f32) -> Runtime<Desk> {
    let mut desk = crate::test_support::window().with_phone(phone);
    desk.machines.open = true;
    desk.settings.theme = crate::theme::find(if dark { "phux-dark" } else { "phux-light" });
    if let Some(phone) = &mut desk.phone {
        phone.keyboard = false;
    }
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        (size.0 as f32, size.1 as f32),
        Env::new(dark, scale),
    );
    rt.set_srgb_blend(true);
    rt.set_system_reduced_motion(true);
    settle_animations(&mut rt);
    let key = format!("machine-color-{LOCAL}");
    crate::test_support::drive::tap(&mut rt, &key, 0.1);
    settle_animations(&mut rt);
    rt
}

fn keyboard_focus(rt: &mut Runtime<Desk>, key: &str) {
    // As in reconnect's regressions: Tx::focus alone does not request reveal.
    rt.update(|_, tx| tx.focus(key, false));
    settle_animations(rt);
    rt.key(rune::KeyEvent {
        key: rune::Key::Tab,
        mods: rune::Mods {
            shift: true,
            ..rune::Mods::default()
        },
    });
    settle_animations(rt);
    rt.key(crate::keys::plain(rune::Key::Tab));
    settle_animations(rt);
}

fn save(
    gpu: &rune::render::Gpu,
    renderer: &mut rune::render::Renderer,
    rt: &mut Runtime<Desk>,
    size: (u32, u32),
    stem: &str,
) {
    let pixels = crate::ui::offscreen_as_app_with_renderer(gpu, renderer, rt, size);
    crate::test_support::snap::frame("settings", stem, rt, size, &pixels, stem);
}

#[test]
fn machine_colour_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for (form, size, phone, scale) in [
        ("desktop", (1100, 720), false, 1),
        ("desktop-min", (640, 360), false, 1),
        ("desktop-narrow", (520, 360), false, 1),
        ("phone", (393, 852), true, 1),
        ("small", (320, 568), true, 1),
        ("phone", (393, 852), true, 2),
        ("small", (320, 568), true, 2),
    ] {
        for (theme, dark) in [("light", false), ("dark", true)] {
            for (case, largest, keyboard) in [
                ("ordinary", false, false),
                ("large", true, false),
                ("keyboard", false, true),
                ("large-keyboard", true, true),
            ] {
                if !phone && case != "ordinary" {
                    continue;
                }
                let mut rt = fixture(size, phone, dark, scale as f32);
                assert_eq!(rt.state.machines.picking.as_deref(), Some(LOCAL));
                rt.update(|d, _| {
                    d.set_accessibility(
                        false,
                        if largest {
                            "UICTContentSizeCategoryAccessibilityXXXL"
                        } else {
                            "UICTContentSizeCategoryL"
                        },
                    );
                    if let Some(phone) = &mut d.phone {
                        phone.keyboard = keyboard;
                    }
                });
                settle_animations(&mut rt);
                let mut renderer = rune::render::Renderer::new(
                    &gpu.device,
                    rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix(),
                );
                renderer.set_srgb_blend(true);
                let stem = format!("machine-colour-{form}-{case}-{theme}-{scale}x");
                let pixels = (size.0 * scale, size.1 * scale);
                save(gpu, &mut renderer, &mut rt, pixels, &stem);
                keyboard_focus(&mut rt, &format!("machine-swatch-{LOCAL}-auto"));
                save(
                    gpu,
                    &mut renderer,
                    &mut rt,
                    pixels,
                    &format!("{stem}-focused"),
                );
            }
        }
    }
}
