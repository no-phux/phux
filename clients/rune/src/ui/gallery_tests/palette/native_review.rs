//! Palette reading/focus/scrolling above native-sized keyboards, at real 2×.
use super::*;

const VIEWPORTS: [(f32, f32); 4] = [
    (393.0, 759.0),
    (320.0, 478.0),
    (393.0, 480.0),
    (320.0, 340.0),
];

fn window(size: (f32, f32), dark: bool, large: bool, state: &str) -> Runtime<Desk> {
    let query = if state == "typed" { "typed" } else { "empty" };
    let mut rt = palette_window(size, true, dark, query, false);
    rt.update(|d, tx| {
        d.native = Some(crate::mobile::Platform::test());
        if large {
            d.set_accessibility(false, "UICTContentSizeCategoryAccessibilityXXXL");
        }
        tx.instant();
    });
    settle(&mut rt);
    if state == "bottom" {
        rt.update(|_, tx| tx.scroll_to_bottom("palette-scroll"));
    }
    if state == "focused" {
        assert!(rt.accessibility_action("palette-row-1", rune::accesskit::Action::Focus, None));
    }
    settle(&mut rt);
    rt
}

pub(super) fn frames(gpu: &rune::render::Gpu) {
    for size in VIEWPORTS {
        for dark in [false, true] {
            for large in [false, true] {
                for state in ["empty", "typed", "bottom", "focused"] {
                    let mut rt = window(size, dark, large, state);
                    let theme = if dark { "dark" } else { "light" };
                    let text = if large { "ax5" } else { "standard" };
                    let name = format!("native-{}x{}-{state}-{text}-{theme}", size.0, size.1);
                    snap(gpu, &mut rt, size, &name);
                }
            }
        }
    }
}

#[test]
fn palette_section_labels_leave_room_for_three_short_keyboard_results() {
    let rt = window((320.0, 340.0), true, false, "typed");
    let list = crate::ui::element(&rt, "palette-scroll");
    for index in 0..3 {
        let row = crate::ui::element(&rt, &format!("palette-row-{index}"));
        assert!(row.rect[3] >= 44.0);
        assert!(
            row.rect[1] >= list.visible[1] - 0.5
                && row.rect[1] + row.rect[3]
                    <= list.visible[1] + list.visible[3] - phux_design::tokens::SPACE.s4 + 0.5,
            "result {index} must be wholly above the edge fade: {row:?} in {list:?}",
        );
    }
}

#[test]
fn palette_section_names_keep_their_requested_caption_size_on_one_line() {
    for size in VIEWPORTS {
        let rt = window(size, true, true, "empty");
        let heading = crate::ui::element(&rt, "palette-section-0");
        let name = rt
            .elements()
            .into_iter()
            .find(|e| e.text.as_deref() == Some("Needs you") && e.path.starts_with(&heading.path))
            .expect("visible section name");
        let scale = rt.state.content_size().factor();
        assert!(scale > crate::desk::accessibility::GRID_CAP);
        let caption = crate::ui::tokens::phone::ty(scale).caption.line_px();
        assert!((name.rect[3] - caption).abs() < 0.5, "{size:?}: {name:?}");
        assert!(name.rect[0] >= heading.rect[0]);
        assert!(name.rect[0] + name.rect[2] <= heading.rect[0] + heading.rect[2] + 0.5);
    }
}

/// AX Focus alone does not request a reveal. Exercise its separate reveal
/// action and real editor-owned keyboard navigation, not a test-only offset.
#[test]
fn native_palette_reveal_actions_show_the_requested_result() {
    let gpu = std::env::var_os("RUNE_PALETTE_SNAP").map(|_| rune::render::Gpu::headless());
    for size in VIEWPORTS {
        for dark in [false, true] {
            for large in [false, true] {
                for keyboard in [false, true] {
                    let mut rt = window(size, dark, large, "empty");
                    if keyboard {
                        pick_second_by_keyboard(&mut rt);
                    } else {
                        for action in [
                            rune::accesskit::Action::Focus,
                            rune::accesskit::Action::ScrollIntoView,
                        ] {
                            assert!(rt.accessibility_action("palette-row-1", action, None));
                        }
                        settle(&mut rt);
                        assert!(crate::ui::element(&rt, "palette-row-1").focused);
                    }
                    assert_requested_result_revealed(&rt);
                    if let Some(gpu) = &gpu {
                        let name = reveal_capture_name(size, dark, large, keyboard);
                        snap(gpu, &mut rt, size, &name);
                    }
                }
            }
        }
    }
}

fn reveal_capture_name(size: (f32, f32), dark: bool, large: bool, keyboard: bool) -> String {
    let theme = if dark { "dark" } else { "light" };
    let text = if large { "ax5" } else { "standard" };
    let method = if keyboard { "keyboard" } else { "ax-reveal" };
    format!("native-{}x{}-{method}-{text}-{theme}", size.0, size.1)
}

fn pick_second_by_keyboard(rt: &mut Runtime<Desk>) {
    // The query owns Tab/arrow selection and keeps text-input focus.
    rt.key(crate::keys::plain(rune::Key::Tab));
    settle(rt);
    assert_eq!(rt.state.palette_picked, 0);
    assert!(rt.state.palette_pick_shown());
    rt.key(crate::keys::plain(rune::Key::Down));
    settle(rt);
    assert_eq!(rt.state.palette_picked, 1);
    assert!(crate::ui::element(rt, "palette-query").focused);
    assert!(super::washed(rt, 1) && !super::washed(rt, 0));
}

fn assert_requested_result_revealed(rt: &Runtime<Desk>) {
    let row = crate::ui::element(rt, "palette-row-1");
    let list = crate::ui::element(rt, "palette-scroll");
    let margin = phux_design::tokens::SPACE.s4;
    let available = list.visible[3] - margin * 2.0;
    // An AX5 row may be taller than this viewport. Require its whole
    // revealable extent, not the impossible promise that all text fits.
    assert!(
        row.visible[3] >= row.rect[3].min(available) - 0.5,
        "focused result must be revealed: {row:?} in {list:?}"
    );
    if row.rect[3] <= available {
        assert!(row.rect[1] >= list.visible[1] + margin - 0.5);
        assert!(row.rect[1] + row.rect[3] <= list.visible[1] + list.visible[3] - margin + 0.5);
    }
}
