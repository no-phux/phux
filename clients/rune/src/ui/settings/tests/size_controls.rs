//! Settings' actual integrated type scaling, not the unscaled isolated sheet.
use super::*;

/// Every form the integrated type-scaling frames cover: phone, window
/// size in points, pixel scale and file tag.
pub(super) const FORMS: [(bool, (u32, u32), u32, &str); 6] = [
    (false, (1100, 720), 1, "desktop"),
    (false, (640, 360), 1, "desktop-min"),
    (true, (393, 852), 1, "phone"),
    (true, (320, 568), 1, "small"),
    (true, (393, 480), 2, "native"),
    (true, (320, 340), 2, "native-small"),
];

/// Dark and large, in the order the frames are exported.
pub(super) const LOOKS: [(bool, bool); 4] =
    [(true, false), (true, true), (false, false), (false, true)];

pub(super) fn look(dark: bool, large: bool) -> String {
    let mode = if dark { "dark" } else { "light" };
    let type_size = if large { "ax5" } else { "standard" };
    format!("{mode}-{type_size}")
}

/// The real window on `category` at an integrated text size.
pub(super) fn scene(
    category: Category,
    phone: bool,
    size: (u32, u32),
    scale: u32,
    large: bool,
    dark: bool,
) -> Runtime<Desk> {
    let mut desk = crate::test_support::settings_window().with_phone(phone);
    desk.settings.theme = crate::theme::find(if dark { "phux-dark" } else { "phux-light" });
    desk.settings_category(category);
    if phone && scale == 2 {
        desk.native = Some(crate::mobile::Platform::test());
    }
    if large {
        if phone {
            desk.set_accessibility(false, "UICTContentSizeCategoryAccessibilityXXXL");
        } else {
            desk.set_text_scale(1.4);
        }
    }
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        (size.0 as f32, size.1 as f32),
        Env::new(dark, scale as f32),
    );
    rt.on_key = Some(Desk::key);
    for _ in 0..3 {
        rt.frame(1.0);
    }
    rt
}

#[test]
fn settings_size_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for (phone, size, scale, tag) in FORMS {
        let controls: &[(Category, &str)] = if phone {
            &[(Category::Terminal, "text-bigger")]
        } else {
            &[
                (Category::Terminal, "text-bigger"),
                (Category::Appearance, "interface-bigger"),
            ]
        };
        for (dark, large) in LOOKS {
            let mut rt = scene(Category::Terminal, phone, size, scale, large, dark);
            let pixels = (size.0 * scale, size.1 * scale);
            let name = format!("size-{tag}-{}", look(dark, large));
            let mut camera = Camera::new(gpu, pixels, name);
            for &(category, control) in controls {
                rt.update(|d, tx| {
                    d.settings_category(category);
                    tx.instant();
                });
                rt.frame(1.0);
                assert!(rt.accessibility_action(control, Action::Focus, None));
                rt.update(|_, tx| {
                    tx.scroll_into_view(control);
                    tx.instant();
                });
                camera.shoot(&mut rt, &format!("-{control}-{scale}x"));
            }
        }
    }
}

#[test]
fn phone_size_controls_keep_their_full_targets_inside_the_card_at_ax5() {
    for size in [(393, 852), (320, 568), (393, 480), (320, 340)] {
        for dark in [true, false] {
            let mut rt = scene(Category::Terminal, true, size, 2, true, dark);
            for font in [8.0, 32.0] {
                rt.update(|d, _| d.settings.font_size = font);
                rt.frame(1.0);
                let value = format!("{font:.0} pt");
                for suffix in ["smaller", "bigger"] {
                    let key = format!("text-{suffix}");
                    reveal(&mut rt, &key);
                    let control = crate::ui::element(&rt, &key);
                    assert_inside_card(control.rect, size.0, &key);
                    assert!(control.rect[2] >= 44.0 && control.rect[3] >= 44.0);
                    for axis in [2, 3] {
                        assert!(
                            (control.visible[axis] - control.rect[axis]).abs() <= 0.5,
                            "{size:?} {key} must be entirely visible: {:?} vs {:?}",
                            control.visible,
                            control.rect,
                        );
                    }
                    let elements = rt.elements();
                    let label = elements
                        .iter()
                        .find(|el| el.text.as_deref() == Some("Text size"))
                        .unwrap();
                    let readout = elements
                        .iter()
                        .find(|el| el.text.as_deref() == Some(value.as_str()))
                        .unwrap();
                    assert_inside_card(label.rect, size.0, "Text size");
                    assert_inside_card(readout.rect, size.0, &value);
                    assert!(
                        label.rect[1] + label.rect[3] <= control.rect[1] + 0.5,
                        "Text size must be above, never overlap, the enlarged controls",
                    );
                }
            }
        }
    }
}

fn reveal(rt: &mut Runtime<Desk>, key: &str) {
    assert!(rt.accessibility_action(key, Action::Focus, None));
    rt.update(|_, tx| {
        tx.scroll_into_view(key);
        tx.instant();
    });
    rt.frame(1.0);
    rt.frame(1.0);
}

fn assert_inside_card(rect: [f32; 4], width: u32, name: &str) {
    assert!(
        rect[0] >= 16.0 && rect[0] + rect[2] <= width as f32 - 16.0 + 0.5,
        "{name} must fit the card: {rect:?}",
    );
}

#[test]
fn phone_text_size_controls_step_and_keep_adjustable_semantics() {
    for size in [(393, 480), (320, 340)] {
        let mut rt = scene(Category::Terminal, true, size, 2, true, true);
        let original = rt.state.settings.font_size;
        reveal(&mut rt, "text-bigger");
        let [x, y, w, h] = rect(&rt, "text-bigger");
        rt.touch(1, rune::TouchPhase::Started, x + w / 2.0, y + h / 2.0, 0.0);
        rt.touch(1, rune::TouchPhase::Ended, x + w / 2.0, y + h / 2.0, 0.05);
        rt.frame(1.0);
        assert_eq!(rt.state.settings.font_size, original + 1.0);
        assert!(rt.accessibility_action("text-size", Action::Decrement, None));
        rt.frame(1.0);
        assert_eq!(rt.state.settings.font_size, original);
        assert!(!rt.state.settings_search_focused());
        for (value, key) in [(8.0, "text-smaller"), (32.0, "text-bigger")] {
            rt.update(|d, _| d.zoom(Some(value)));
            rt.frame(1.0);
            reveal(&mut rt, key);
            assert!(rt.accessibility_action(key, Action::Click, None));
            rt.frame(1.0);
            assert_eq!(
                rt.state.settings.font_size, value,
                "the limit remains clamped"
            );
        }
    }
}

#[test]
fn phone_hides_noop_interface_size_while_desktop_keeps_it() {
    for size in [(393, 480), (320, 340)] {
        let mut rt = scene(Category::Appearance, true, size, 2, true, true);
        for key in ["interface-size", "interface-smaller", "interface-bigger"] {
            assert!(rt.find(key).is_none(), "{size:?}: {key} is desktop only");
        }
        assert!(
            rt.elements()
                .iter()
                .all(|el| el.text.as_deref() != Some("Interface size")),
            "{size:?}: Interface size heading must not show on phone",
        );
        rt.update(|d, _| d.set_interface_size(Some(200)));
        rt.frame(1.0);
        assert!(
            (rt.state.ui_zoom() - 1.0).abs() <= f32::EPSILON,
            "phone chrome zoom follows OS Dynamic Type, not desktop interface_size",
        );
        assert!(
            crate::ui::setting_items(&rt.state, "interface")
                .iter()
                .all(|item| item.title != "Interface size"),
            "phone palette must not offer no-op Interface size",
        );
        assert!(rt.accessibility_action("settings-query", Action::Focus, None));
        rt.key(crate::keys::plain(Key::Text("interface".into())));
        rt.frame(1.0);
        for key in ["interface-size", "interface-smaller", "interface-bigger"] {
            assert!(
                rt.find(key).is_none(),
                "{size:?}: searching interface must not reveal {key} on phone",
            );
        }
    }
    for size in [(1100, 720), (640, 360)] {
        let mut rt = scene(Category::Appearance, false, size, 1, false, true);
        rt.update(|d, _| d.set_interface_size(None));
        rt.frame(1.0);
        assert!(
            crate::ui::setting_items(&rt.state, "interface")
                .iter()
                .any(|item| item.title == "Interface size"),
            "desktop palette keeps Interface size",
        );
        reveal(&mut rt, "interface-bigger");
        assert!(rt.accessibility_action("interface-bigger", Action::Click, None));
        rt.frame(1.0);
        assert_eq!(rt.state.settings.interface_size, 110);
        assert!((rt.state.ui_zoom() - 1.1).abs() <= 0.001);
        assert!(rt.accessibility_action("interface-size", Action::Decrement, None));
        rt.frame(1.0);
        assert_eq!(rt.state.settings.interface_size, 100);
        assert!((rt.state.ui_zoom() - 1.0).abs() <= 0.001);
        for (value, key) in [(80, "interface-smaller"), (200, "interface-bigger")] {
            rt.update(|d, _| d.set_interface_size(Some(value)));
            rt.frame(1.0);
            reveal(&mut rt, key);
            assert!(rt.accessibility_action(key, Action::Click, None));
            rt.frame(1.0);
            assert_eq!(
                rt.state.settings.interface_size, value,
                "the desktop limit remains clamped"
            );
        }
    }
}

#[test]
fn tab_reveals_phone_size_buttons_without_a_manual_scroll_request() {
    for size in [(393, 480), (320, 340)] {
        let mut rt = scene(Category::Terminal, true, size, 2, true, true);
        // Search leads the page: Tab forward moves straight into the first
        // interactive Terminal setting (Text size) and its buttons, revealing
        // them below the preview without a manual scroll request.
        assert!(rt.accessibility_action("settings-query", Action::Focus, None));
        rt.frame(1.0);
        for key in ["text-size", "text-smaller", "text-bigger"] {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::default(),
            });
            rt.frame(1.0);
            rt.frame(1.0);
            let button = crate::ui::element(&rt, key);
            assert!(button.focused, "{key} is reached by Tab");
            if key != "text-size" {
                for axis in [2, 3] {
                    assert!(
                        (button.visible[axis] - button.rect[axis]).abs() <= 0.5,
                        "{size:?} {key} is fully revealed by keyboard navigation",
                    );
                }
            }
        }
    }
}
