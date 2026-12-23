use super::*;

#[test]
fn folded_tabs_visual_review_frames() {
    if crate::test_support::snap::dir("navigation").is_none() {
        return;
    }
    let gpu = crate::test_support::gpu();
    for (dark, theme) in [(true, "dark"), (false, "light")] {
        let mut rt = window(dark);
        rt.set_viewport((1100.0, 720.0), SCALE);
        rt.set_titlebar_inset(
            rune::Chrome {
                traffic_lights: Some((14.0, 14.0)),
                ..rune::Chrome::DEFAULT
            }
            .titlebar_inset(),
        );
        rt.set_system_reduced_motion(true);
        rt.update(|d, _| {
            d.pending = None;
            d.connection.layout = Some(LayoutNode::Leaf(ResourceId::local(1)));
            d.set_sidebar_open(false);
        });
        let format = rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix();
        let mut renderer = rune::render::Renderer::new(&gpu.device, format);
        renderer.set_srgb_blend(true);
        for (count, tag) in [(3, "several"), (1, "one")] {
            rt.update(|d, _| d.connection.tabs.list.truncate(count));
            let name = format!("folded-tabs-{theme}-{tag}-1100x720-2x");
            sidebar_focus::capture(gpu, &mut renderer, &mut rt, (1100, 720), &name);
            assert!(rt.find("tab-0").is_some() && rt.find("tab-new").is_some());
            assert!(!rt.state.sidebar_shown());
        }
    }
}

#[test]
fn crowded_tabs_visual_review_frames() {
    if crate::test_support::snap::dir("navigation").is_none() {
        return;
    }
    let gpu = crate::test_support::gpu();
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
                rt.set_viewport((f32::from(size.0), f32::from(size.1)), SCALE);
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
                            stacked: Vec::new(),
                            locked: id == 9,
                        })
                        .collect();
                });
                let format = rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix();
                let mut renderer = rune::render::Renderer::new(&gpu.device, format);
                renderer.set_srgb_blend(true);
                let name = format!("workspace-tabs-{theme}-{mode}-end-{}x{}-2x", size.0, size.1);
                sidebar_focus::capture(gpu, &mut renderer, &mut rt, size, &name);
                if mode == "normal" && size.0 == 1100 {
                    rt.update(|d, _| {
                        // The fixture's live terminal is the first destination.
                        for (index, tab) in d.connection.tabs.list.iter_mut().enumerate() {
                            tab.active = index == 0;
                        }
                        d.find_tab();
                    });
                    let name = format!("tab-finder-{theme}-1100x720-2x");
                    sidebar_focus::capture(gpu, &mut renderer, &mut rt, size, &name);
                    assert!(rt.find("palette-row-0").is_some());
                }
            }
        }
    }
}

/// A tab's hover preview over the populated window: an agent's tab working
/// and needing you, and one whose agent is done.
#[test]
fn tab_preview_visual_review_frames() {
    if crate::test_support::snap::dir("navigation").is_none() {
        return;
    }
    let gpu = crate::test_support::gpu();
    for (dark, theme) in [(true, "dark"), (false, "light")] {
        let mut rt = window(dark);
        rt.set_viewport((1100.0, 720.0), SCALE);
        rt.set_titlebar_inset(
            rune::Chrome {
                traffic_lights: Some((14.0, 14.0)),
                ..rune::Chrome::DEFAULT
            }
            .titlebar_inset(),
        );
        rt.set_system_reduced_motion(true);
        rt.update(|d, _| {
            // The strip rides the title bar while the sidebar is folded.
            d.sidebar_open = false;
            d.pending = None;
            let tab = |id: u8, name: &str, resources: &[u32]| Tab {
                id: [id; 16],
                name: name.to_owned(),
                resources: resources.iter().copied().map(ResourceId::local).collect(),
                active: id == 1,
                stacked: Vec::new(),
                locked: false,
            };
            d.connection.tabs.list = vec![
                tab(1, "build", &[1, 2]),
                tab(2, "review", &[3]),
                tab(3, "cargo test", &[4]),
            ];
        });
        crate::test_support::drive::settle(&mut rt);
        let format = rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix();
        let mut renderer = rune::render::Renderer::new(&gpu.device, format);
        renderer.set_srgb_blend(true);
        for (id, tag) in [(1, "needs-you"), (2, "done")] {
            rt.update(move |d, _| d.show_tab_preview([id; 16]));
            let name = format!("tab-preview-{theme}-{tag}-1100x720-2x");
            sidebar_focus::capture(gpu, &mut renderer, &mut rt, (1100, 720), &name);
            assert!(rt.find("tab-preview").is_some(), "{name}: the preview");
        }
    }
}
