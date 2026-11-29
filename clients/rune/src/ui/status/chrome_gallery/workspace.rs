use super::*;

#[test]
fn crowded_tabs_visual_review_frames() {
    if std::env::var_os("RUNE_NAVIGATION_SNAP").is_none() {
        return;
    }
    let gpu = rune::render::Gpu::headless();
    let chrome = rune::Chrome {
        traffic_lights: Some((14.0, 14.0)),
        ..rune::Chrome::DEFAULT
    };
    let titles = [
        "Deploy staging",
        "Audit checkout",
        "Build docs",
        "Review patches",
        "Follow build logs",
        "Repair mobile tests",
        "Recheck settings",
        "Compare accessibility",
        "Write release notes",
        "Check archive",
        "Sync backends",
        "Polish desktop navigation",
    ];
    for size in [(1100, 720), (640, 360)] {
        for (dark, theme) in [(true, "dark"), (false, "light")] {
            for mode in ["normal", "large", "forced"] {
                let mut rt = window(dark);
                rt.set_viewport((f32::from(size.0), f32::from(size.1)), scale());
                rt.set_titlebar_inset(chrome.titlebar_inset());
                rt.set_system_reduced_motion(true);
                if mode == "forced" {
                    rt.set_system_contrast(Some(crate::test_support::visual::forced_colors(dark)));
                }
                rt.update(|d, _| {
                    d.sidebar_open = false;
                    d.pending = None;
                    if mode == "large" {
                        d.set_interface_size(Some(140));
                    }
                    d.connection.tabs.list = titles
                        .into_iter()
                        .zip(1..)
                        .map(|(name, id)| Tab {
                            id: [id; 16],
                            name: name.to_owned(),
                            resources: vec![ResourceId::local(u32::from(id))],
                            active: id as usize == titles.len(),
                            locked: id == 9,
                        })
                        .collect();
                });
                let format = rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix();
                let mut renderer = rune::render::Renderer::new(&gpu.device, format);
                renderer.set_srgb_blend(true);
                let name = format!("workspace-tabs-{theme}-{mode}-end-{}x{}-2x", size.0, size.1);
                sidebar_focus::capture(&gpu, &mut renderer, &mut rt, size, &name);
            }
        }
    }
}
