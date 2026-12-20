//! The folded sidebar's strip: the session menu at the head of the tabs,
//! closed and open over the hierarchy fixture's sessions.

use super::*;

#[test]
fn folded_session_menu_visual_review_frames() {
    if crate::test_support::snap::dir("navigation").is_none() {
        return;
    }
    let gpu = crate::test_support::gpu();
    for (dark, theme) in [(true, "dark"), (false, "light")] {
        let mut rt = window((1100, 720), dark, "normal");
        rt.update(|d, _| {
            d.set_sidebar_open(false);
            let mut only = crate::test_support::tab(1, true);
            only.name = "Polish session navigation".to_owned();
            only.resources.push(ResourceId::local(1));
            d.connection.tabs.list = vec![only];
        });
        crate::test_support::drive::settle(&mut rt);
        let format = rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix();
        let mut renderer = rune::render::Renderer::new(&gpu.device, format);
        renderer.set_srgb_blend(true);
        for open in [false, true] {
            if open {
                rt.update(|d, _| d.toggle_session_menu());
            }
            let state = if open { "open" } else { "closed" };
            let name = format!("folded-session-menu-{theme}-{state}-1100x720-2x");
            super::super::sidebar_focus::capture(gpu, &mut renderer, &mut rt, (1100, 720), &name);
            assert!(!rt.state.sidebar_shown());
            assert!(rt.find("session-switch").is_some() && rt.find("tab-0").is_some());
            assert_eq!(rt.find("session-menu-menu").is_some(), open);
        }
    }
}
