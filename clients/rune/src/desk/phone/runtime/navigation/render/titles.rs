//! Resource names get a bounded reading measure, without smaller Dynamic Type.
use super::*;
use crate::ui::element;

const NAMES: [&str; 3] = [
    "Review authentication changes for production",
    "Review authentication changes for staging",
    "authentication_reconnect_workstation_validation",
];
const FORMS: [((u32, u32), u32, bool); 4] = [
    ((393, 852), 1, false),
    ((320, 568), 1, false),
    ((393, 480), 2, true),
    ((320, 340), 2, true),
];
const SIZES: [(&str, &str); 3] = [
    ("standard", "UICTContentSizeCategoryL"),
    ("xxxl", "UICTContentSizeCategoryXXXL"),
    ("ax5", "UICTContentSizeCategoryAccessibilityXXXL"),
];
const ROWS: [(&str, &str, &str); 3] = [
    (
        "attention",
        "phone-needs-you-pane-@2",
        "phone-needs-you-pane-title-@2",
    ),
    (
        "current",
        "phone-session-pane-@1",
        "phone-session-pane-title-@1",
    ),
    (
        "next",
        "phone-session-pane-@2",
        "phone-session-pane-title-@2",
    ),
];

fn fixture(
    size: (u32, u32),
    scale: u32,
    native: bool,
    category: &str,
    dark: bool,
) -> (std::sync::Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = detailed_at(size, scale as f32);
    rt.set_system_reduced_motion(true);
    rt.set_srgb_blend(true);
    rt.update(|d, _| {
        d.settings.theme = crate::theme::find(if dark { "phux" } else { "phux-light" });
        d.set_accessibility(false, category);
        if native {
            d.native = Some(crate::mobile::Platform::test());
        }
        for (pane, name) in d
            .connection
            .topology
            .as_mut()
            .unwrap()
            .panes
            .iter_mut()
            .zip(NAMES)
        {
            pane.name = Some(name.to_owned());
        }
        d.open_phone_sessions();
    });
    settle_for_snapshot(&mut rt);
    (client, rt)
}

fn reveal(rt: &mut Runtime<Desk>, key: &str) {
    crate::desk::phone::runtime::navigation::canvas::focus_by_tab(rt, key);
    settle_for_snapshot(rt);
}

fn bounded_name(rt: &Runtime<Desk>, row: &str, title: &str, lines: f32) {
    let row = element(rt, row);
    let title = element(rt, title);
    let style = title.text_style.as_ref().unwrap();
    let expected = crate::ui::tokens::phone::ty(rt.state.content_size().factor()).body;
    assert_eq!(style.size, expected.size, "never shrink the requested type");
    let line = expected.line_px();
    assert!(title.rect[3] >= line - 0.5, "{title:?}");
    assert!(title.rect[3] <= line * lines + 0.5, "{title:?}");
    let measured = title.text_size.unwrap();
    assert!(measured[0] <= title.rect[2] + 0.5, "{title:?}");
    let viewport = element(rt, "phone-session-list").visible;
    let ring = phux_design::tokens::SPACE.focus_ring;
    let clearance = ring.width + ring.offset;
    for axis in [0, 1] {
        assert!(title.rect[axis] >= row.rect[axis] - 0.5, "{title:?}");
        assert!(
            title.rect[axis] + title.rect[axis + 2] <= row.rect[axis] + row.rect[axis + 2] + 0.5,
            "{title:?} outside {row:?}"
        );
        assert!(
            row.rect[axis] - clearance >= viewport[axis] - 0.5
                && row.rect[axis] + row.rect[axis + 2] + clearance
                    <= viewport[axis] + viewport[axis + 2] + 0.5,
            "focus ring outside viewport: {row:?} in {viewport:?}"
        );
        assert!(
            row.visible[axis + 2] >= row.rect[axis + 2] - 0.5,
            "partial row: {row:?}"
        );
    }
    assert!(row.visible[2] >= 44.0 && row.visible[3] >= 44.0, "{row:?}");
    assert!(row.focused && row.focus_visible, "{row:?}");
    assert!(row.label.unwrap().contains(title.text.as_deref().unwrap()));
}

#[test]
fn session_resource_names_use_two_lines_without_growing_accessibility_rows() {
    for (size, scale, native) in FORMS {
        for (text, category) in SIZES {
            let (client, mut rt) = fixture(size, scale, native, category, true);
            let selected = rt.state.connection.shown.as_ref().unwrap().resource.clone();
            for (_, row, title) in ROWS {
                reveal(&mut rt, row);
                let lines = if text == "ax5" { 1.0 } else { 2.0 };
                bounded_name(&rt, row, title, lines);
                if text != "ax5" {
                    let title = element(&rt, title);
                    let line = crate::ui::tokens::phone::ty(rt.state.content_size().factor())
                        .body
                        .line_px();
                    assert!(title.rect[3] > line * 1.5, "{title:?}");
                }
            }
            if text == "ax5" {
                let current = element(&rt, "phone-session-pane-title-@1").rect;
                let next = element(&rt, "phone-session-pane-title-@2").rect;
                let check = element(&rt, "phone-session-current-@1").rect;
                assert!(
                    next[2] >= current[2] + check[2] - 0.5,
                    "{next:?} vs {current:?}"
                );
            }
            assert_eq!(
                rt.state.connection.shown.as_ref().unwrap().resource,
                selected
            );
            no_terminal_input(&client);
        }
    }
}

fn choose(rt: &mut Runtime<Desk>, route: &str) {
    let key = "phone-session-pane-@2";
    match route {
        "touch" => {
            let title = element(rt, "phone-session-pane-title-@2").rect;
            let (x, y) = (title[0] + title[2] / 2.0, title[1] + title[3] - 2.0);
            rt.touch(7, TouchPhase::Started, x, y, 1.0);
            rt.touch(7, TouchPhase::Ended, x, y, 1.05);
        }
        "pointer" => {
            let title = element(rt, "phone-session-pane-title-@2").rect;
            let (x, y) = (title[0] + title[2] / 2.0, title[1] + title[3] - 2.0);
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
        }
        "keyboard" => {
            rt.key(crate::keys::plain(Key::Enter));
        }
        "accessibility" => {
            assert!(rt.accessibility_action(key, rune::accesskit::Action::Click, None));
        }
        _ => unreachable!(),
    }
    settle_ticks(rt);
}

#[test]
fn expanded_resource_names_keep_every_selection_route_and_terminal_input_owner() {
    for (size, scale, native) in FORMS {
        for route in ["touch", "pointer", "keyboard", "accessibility"] {
            let (client, mut rt) = fixture(size, scale, native, SIZES[0].1, true);
            reveal(&mut rt, "phone-session-pane-@2");
            let title = element(&rt, "phone-session-pane-title-@2");
            assert!(title.rect[3] > crate::ui::tokens::phone::ty(1.0).body.line_px() * 1.5);
            let layout = rt.state.connection.layout.clone();
            let topology = rt.state.connection.topology.clone();
            let _ = client.take_outbound();
            choose(&mut rt, route);
            rt.update(crate::desk::Desk::pass_pick_hold);
            settle_ticks(&mut rt);
            assert!(rt.state.phone_page().is_none(), "{route}");
            assert_eq!(
                rt.state.connection.wanted.as_ref().unwrap().0,
                ResourceId::local(2),
                "{route}"
            );
            assert_eq!(rt.state.connection.layout, layout);
            assert_eq!(rt.state.connection.topology, topology);
            no_terminal_input(&client);
        }
    }
}

#[test]
fn phone_resource_titles_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for (size, scale, native) in FORMS {
        for (appearance, dark) in [("light", false), ("dark", true)] {
            for (text, category) in SIZES {
                let (client, mut rt) = fixture(size, scale, native, category, dark);
                let mut renderer = app_renderer(gpu);
                for (stage, key, _) in ROWS {
                    reveal(&mut rt, key);
                    renderer.paint(
                        &mut rt,
                        (size.0 * scale, size.1 * scale),
                        &format!("titles-{text}-{appearance}-native-{native}-{stage}-{scale}x"),
                    );
                }
                no_terminal_input(&client);
            }
        }
    }
}
