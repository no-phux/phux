//! Supplementary shared-toast coverage; not transport/upgrade qualification.
use super::*;

#[test]
fn phone_offer_visual_review_frames() {
    let Some(out) = std::env::var_os("RUNE_TOAST_SNAP") else {
        return;
    };
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let gpu = rune::render::Gpu::headless();
    for size in [(393, 852), (320, 568), (393, 480), (320, 340)] {
        for light in [false, true] {
            for large in [false, true] {
                render_offer(&gpu, &out, size, light, large);
            }
        }
    }
}

fn render_offer(
    gpu: &rune::render::Gpu,
    out: &std::path::Path,
    size: (u32, u32),
    light: bool,
    large: bool,
) {
    let (_client, mut rt) = phone((size.0 as f32, size.1 as f32), light);
    rt.set_srgb_blend(true);
    let mut renderer = rune::render::Renderer::new(
        &gpu.device,
        rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix(),
    );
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
    press_host_button(&mut rt, "phone-compose");
    write(
        &mut Bridge::default(),
        &mut rt,
        "Keep this draft while reviewing feedback.",
    );
    rt.update(|d, _| {
        d.offer(
            "This Mac: The server is too old for this action. Upgrading it keeps every pane.",
            "Upgrade server",
            |_| {},
        )
    });
    capture(gpu, &mut renderer, &mut rt, out, light, large, "offer-top");
    rt.update(|_, tx| tx.scroll_to_instant("toast-words", 0.0, 100_000.0));
    capture(
        gpu,
        &mut renderer,
        &mut rt,
        out,
        light,
        large,
        "offer-bottom",
    );
    rt.update(|_, tx| tx.focus("toast-offer", false));
    rt.key(rune::KeyEvent {
        key: rune::Key::Tab,
        mods: rune::Mods {
            shift: true,
            ..rune::Mods::default()
        },
    });
    rt.key(crate::keys::plain(rune::Key::Tab));
    capture(
        gpu,
        &mut renderer,
        &mut rt,
        out,
        light,
        large,
        "offer-focused",
    );
}
