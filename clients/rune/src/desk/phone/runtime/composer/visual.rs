use super::*;
use crate::num;

mod offers;

#[test]
fn phone_composer_visual_review_frames() {
    let Some(out) = crate::test_support::snap::dir("navigation") else {
        return;
    };
    let gpu = crate::test_support::gpu();
    for (width, height) in [(393, 852), (320, 568), (393, 480), (320, 340)] {
        for light in [false, true] {
            for large in [false, true] {
                let (_client, mut rt) = phone((width as f32, height as f32), light);
                rt.set_srgb_blend(true);
                let format = rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix();
                let mut renderer = rune::render::Renderer::new(&gpu.device, format);
                renderer.set_srgb_blend(true);
                let mut shot = Shot {
                    gpu,
                    renderer: &mut renderer,
                    out: &out,
                    light,
                    large,
                };
                look(&mut rt, light, large);
                composer_states(&mut shot, &mut rt);
            }
        }
    }
}

/// The theme and text size a frame is painted in.
fn look(rt: &mut Runtime<Desk>, light: bool, large: bool) {
    rt.update(|d, _| {
        d.choose_theme(crate::theme::find(if light {
            "phux-light"
        } else {
            "phux"
        }));
        d.set_accessibility(
            true,
            if large {
                "UICTContentSizeCategoryAccessibilityXXXL"
            } else {
                "UICTContentSizeCategoryL"
            },
        );
    });
    settle_ticks(rt);
}

/// Empty, draft, sending, an unknown receipt (scrolled and focused), then
/// a delivered one.
fn composer_states(shot: &mut Shot<'_>, rt: &mut Runtime<Desk>) {
    let mut bridge = Bridge::default();
    press_host_button(rt, "phone-compose");
    shot.take(rt, "empty");
    write(
        &mut bridge,
        rt,
        "Check the failing test, then explain what changed. 🦊",
    );
    shot.take(rt, "draft");
    press_host_button(rt, "phone-compose-send");
    let owner = rt.state.composer_owner().unwrap();
    let delivery = sending(rt, &owner);
    shot.take(rt, "sending");
    rt.update(|d, _| {
        assert!(d.composer_delivered(delivery, DeliveryOutcome::Unknown, None, ""));
    });
    settle_ticks(rt);
    shot.take(rt, "unknown");
    unknown_receipt_frames(shot, rt);
    rt.update(|_, tx| {
        tx.scroll_to_instant("toast-words", 0.0, 0.0);
        tx.focus(crate::desk::phone::composer::FIELD, true);
    });
    settle_ticks(rt);
    press_host_button(rt, "phone-compose-send");
    let delivery = sending(rt, &owner);
    rt.update(|d, _| {
        assert!(d.composer_delivered(delivery, DeliveryOutcome::Delivered, None, ""));
    });
    settle_ticks(rt);
    assert!(bridge.snapshot(rt).text.is_empty());
    shot.take(rt, "delivered");
}

/// The unknown receipt scrolled to its end, then with its close focused.
fn unknown_receipt_frames(shot: &mut Shot<'_>, rt: &mut Runtime<Desk>) {
    rt.update(|_, tx| tx.scroll_to_instant("toast-words", 0.0, 100_000.0));
    settle_ticks(rt);
    shot.take(rt, "unknown-bottom");
    rt.update(|_, tx| tx.focus("toast-close", false));
    rt.key(rune::KeyEvent {
        key: rune::Key::Tab,
        mods: rune::Mods {
            shift: true,
            ..rune::Mods::default()
        },
    });
    rt.key(crate::keys::plain(rune::Key::Tab));
    settle_ticks(rt);
    shot.take(rt, "unknown-focused");
}

/// The delivery id of the draft `owner` is sending.
fn sending(rt: &Runtime<Desk>, owner: &crate::desk::phone::composer::Owner) -> u64 {
    rt.state
        .composer_draft(owner)
        .unwrap()
        .sending
        .as_ref()
        .unwrap()
        .id
}

/// Where and how a composer frame is painted.
struct Shot<'a> {
    gpu: &'a rune::render::Gpu,
    renderer: &'a mut rune::render::Renderer,
    out: &'a std::path::Path,
    light: bool,
    large: bool,
}

impl Shot<'_> {
    fn take(&mut self, rt: &mut Runtime<Desk>, state: &str) {
        capture(
            self.gpu,
            self.renderer,
            rt,
            self.out,
            self.light,
            self.large,
            state,
        );
    }
}

fn capture(
    gpu: &rune::render::Gpu,
    renderer: &mut rune::render::Renderer,
    rt: &mut Runtime<Desk>,
    out: &std::path::Path,
    light: bool,
    large: bool,
    state: &str,
) {
    crate::test_support::drive::settle(rt);
    let (width, height) = rt.viewport();
    let size = (num::sat_u32(width) * 2, num::sat_u32(height) * 2);
    let pixels = crate::ui::offscreen_as_app_with_renderer(gpu, renderer, rt, size);
    let theme = if light { "light" } else { "dark" };
    let text = if large { "ax5" } else { "standard" };
    crate::test_support::snap::write(
        &out.join(format!(
            "composer-{theme}-{text}-{state}-{width}x{height}-2x.png"
        )),
        rt,
        size,
        &pixels,
        "Native-sized terminal composer; withheld receipt is not transport proof",
    );
}
