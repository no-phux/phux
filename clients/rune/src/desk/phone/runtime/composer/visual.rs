use super::*;

mod offers;

#[test]
fn phone_composer_visual_review_frames() {
    let Some(out) = std::env::var_os("RUNE_NAVIGATION_SNAP") else {
        return;
    };
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let gpu = rune::render::Gpu::headless();
    for (width, height) in [(393, 852), (320, 568), (393, 480), (320, 340)] {
        for light in [false, true] {
            for large in [false, true] {
                let (_client, mut rt) = phone((width as f32, height as f32), light);
                rt.set_srgb_blend(true);
                let format = rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix();
                let mut renderer = rune::render::Renderer::new(&gpu.device, format);
                renderer.set_srgb_blend(true);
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
                settle(&mut rt);
                let mut bridge = Bridge::default();
                press_host_button(&mut rt, "phone-compose");
                capture(&gpu, &mut renderer, &mut rt, &out, light, large, "empty");
                write(
                    &mut bridge,
                    &mut rt,
                    "Check the failing test, then explain what changed. 🦊",
                );
                capture(&gpu, &mut renderer, &mut rt, &out, light, large, "draft");
                press_host_button(&mut rt, "phone-compose-send");
                let owner = rt.state.composer_owner().unwrap();
                let delivery = rt
                    .state
                    .composer_draft(&owner)
                    .unwrap()
                    .sending
                    .as_ref()
                    .unwrap()
                    .0;
                capture(&gpu, &mut renderer, &mut rt, &out, light, large, "sending");
                rt.update(|d, _| {
                    assert!(d.composer_delivered(delivery, DeliveryOutcome::Unknown, ""))
                });
                settle(&mut rt);
                capture(&gpu, &mut renderer, &mut rt, &out, light, large, "unknown");
                rt.update(|_, tx| tx.scroll_to_instant("toast-words", 0.0, 100_000.0));
                settle(&mut rt);
                capture(
                    &gpu,
                    &mut renderer,
                    &mut rt,
                    &out,
                    light,
                    large,
                    "unknown-bottom",
                );
                rt.update(|_, tx| tx.focus("toast-close", false));
                rt.key(rune::KeyEvent {
                    key: rune::Key::Tab,
                    mods: rune::Mods {
                        shift: true,
                        ..rune::Mods::default()
                    },
                });
                rt.key(crate::keys::plain(rune::Key::Tab));
                settle(&mut rt);
                capture(
                    &gpu,
                    &mut renderer,
                    &mut rt,
                    &out,
                    light,
                    large,
                    "unknown-focused",
                );
                rt.update(|_, tx| {
                    tx.scroll_to_instant("toast-words", 0.0, 0.0);
                    tx.focus(crate::desk::phone::composer::FIELD, true);
                });
                settle(&mut rt);
                press_host_button(&mut rt, "phone-compose-send");
                let delivery = rt
                    .state
                    .composer_draft(&owner)
                    .unwrap()
                    .sending
                    .as_ref()
                    .unwrap()
                    .0;
                rt.update(|d, _| {
                    assert!(d.composer_delivered(delivery, DeliveryOutcome::Delivered, ""))
                });
                settle(&mut rt);
                assert!(bridge.snapshot(&rt).text.is_empty());
                capture(
                    &gpu,
                    &mut renderer,
                    &mut rt,
                    &out,
                    light,
                    large,
                    "delivered",
                );
            }
        }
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
    crate::test_support::server::settle(rt);
    let (width, height) = rt.viewport;
    let size = (width as u32 * 2, height as u32 * 2);
    let pixels = crate::ui::offscreen_as_app_with_renderer(gpu, renderer, rt, size);
    let theme = if light { "light" } else { "dark" };
    let text = if large { "ax5" } else { "standard" };
    crate::test_support::visual::write(
        &out.join(format!(
            "composer-{theme}-{text}-{state}-{width}x{height}-2x.png"
        )),
        rt,
        size,
        &pixels,
        "Native-sized terminal composer; withheld receipt is not transport proof",
    );
}
