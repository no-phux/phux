//! Theme rows at the actual integrated phone and desktop text sizes.
use super::size_controls::{FORMS, LOOKS, look, scene};
use super::*;

fn reveal(rt: &mut Runtime<Desk>) {
    assert!(rt.accessibility_action("settings-theme", Action::Focus, None));
    rt.update(|_, tx| {
        tx.scroll_into_view("settings-theme");
        tx.instant();
    });
    rt.frame(1.0);
    rt.frame(1.0);
}

#[test]
fn settings_theme_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for (phone, size, scale, tag) in FORMS {
        for (dark, large) in LOOKS {
            let mut rt = scene(Category::Appearance, phone, size, scale, large, dark);
            let pixels = (size.0 * scale, size.1 * scale);
            let name = format!("theme-{tag}-{}", look(dark, large));
            let mut camera = Camera::new(gpu, pixels, name);
            reveal(&mut rt);
            camera.shoot(&mut rt, &format!("-revealed-{scale}x"));
            // A row taller than the viewport reveals its bottom on focus.
            // Also retain its heading where a user can scroll to read it.
            rt.update(|_, tx| {
                tx.scroll_key_to("settings-theme", 24.0);
                tx.instant();
            });
            camera.shoot(&mut rt, &format!("-heading-{scale}x"));
            assert!(rt.accessibility_action("settings-query", Action::Focus, None));
            rt.key(crate::keys::plain(Key::Text("theme".into())));
            rt.frame(1.0);
            camera.shoot(&mut rt, &format!("-search-{scale}x"));
            let original = rt.state.settings.theme;
            theme_query(&mut rt);
            camera.shoot(&mut rt, &format!("-chooser-{scale}x"));
            rt.key(crate::keys::plain(Key::Escape));
            rt.frame(1.0);
            assert!(rt.state.settings_open && !rt.state.palette_open);
            assert_eq!(rt.state.settings.theme, original);
            reveal(&mut rt);
            camera.shoot(&mut rt, &format!("-cancelled-{scale}x"));
            theme_query(&mut rt);
            rt.key(crate::keys::plain(Key::Enter));
            rt.frame(1.0);
            assert!(rt.state.settings_open && !rt.state.palette_open);
            assert_eq!(rt.state.settings.theme, crate::theme::find("nord"));
            reveal(&mut rt);
            camera.shoot(&mut rt, &format!("-accepted-{scale}x"));
        }
    }
}

#[test]
fn large_phone_theme_names_wrap_below_the_title_without_a_narrow_value_column() {
    for size in [(393, 852), (320, 568), (393, 480), (320, 340)] {
        for theme in [
            None,
            crate::theme::find("phux-light"),
            crate::theme::find("catppuccin-mocha"),
        ] {
            let mut rt = scene(Category::Appearance, true, size, 2, true, false);
            rt.update(|d, tx| {
                d.settings.theme = theme;
                tx.instant();
                tx.scroll_key_to("settings-theme", 24.0);
            });
            rt.frame(1.0);
            rt.frame(1.0);
            let elements = rt.elements();
            let button = crate::ui::element(&rt, "settings-theme");
            let copy = |text: &str| {
                elements
                    .iter()
                    .find(|e| {
                        e.path.starts_with(&format!("{}/", button.path))
                            && e.text.as_deref() == Some(text)
                    })
                    .unwrap()
                    .rect
            };
            let title = copy("Theme");
            let value = copy(theme.map_or("System", |t| t.name));
            let detail = copy("Tap a theme to keep it. Cancel restores the previous theme.");
            assert!(
                title[1] + title[3] <= value[1],
                "title precedes value: {title:?} {value:?}"
            );
            assert!(
                value[1] + value[3] < detail[1],
                "help starts below the name"
            );
            let tokens = crate::ui::Tokens::for_phone(
                &rt.state,
                false,
                theme,
                crate::ui::tokens::phone::Scale::Free,
            );
            let line = tokens.ty.body.line_px();
            assert!(value[3] >= line - 0.5, "the requested type is not shrunk");
            if theme == crate::theme::find("phux-light") {
                assert!(
                    (value[3] - line).abs() < 0.5,
                    "phux Light uses one natural line, not the old narrow column: \
                     viewport={size:?}, value={value:?}, title={title:?}, \
                     button={:?}, expected_line={line}, font_families={:?}",
                    button.rect,
                    rt.text.families()
                );
            }
            assert!(
                detail[2] >= button.rect[2] - 32.5,
                "help uses the full content gutter"
            );
            for rect in [title, value, detail] {
                assert!(rect[0] >= 32.0 && rect[0] + rect[2] <= size.0 as f32 - 31.5);
            }
            assert!(button.visible[2] >= 44.0 && button.visible[3] >= 44.0);
        }
    }
}

#[test]
fn phone_picker_previews_and_keeps_cyber_terminal_without_changing_style() {
    use crate::test_support::drive::{settle_animations, tap};
    use crate::ui::tokens::phone::Scale;

    let mut rt = scene(Category::Appearance, true, (393, 852), 2, false, true);
    let cyber = crate::theme::find("cyber-terminal").unwrap();
    assert!(rt.accessibility_action("settings-theme", Action::Click, None));
    rt.frame(1.0);
    rt.key(crate::keys::plain(Key::Text("Cyber Terminal".into())));
    settle_animations(&mut rt);
    assert_eq!(rt.state.settings.theme, Some(cyber));
    let preview = Tokens::for_phone(&rt.state, true, rt.state.theme(), Scale::Free);
    assert!(preview.kit.radius.md > 0.0);
    assert_eq!(preview.roles.accent.accent.rgb().to_u32(), cyber.accent);
    tap(&mut rt, "palette-row-0", 0.3);
    settle_animations(&mut rt);
    assert!(rt.state.settings_open && !rt.state.palette_open);
    assert_eq!(
        rt.state.terminal_theme().background,
        cyber.terminal().background
    );
    assert_eq!(rt.state.settings.theme, Some(cyber));
}

#[test]
fn phone_theme_help_matches_tap_to_keep_and_cancel_to_restore() {
    use crate::test_support::drive::{settle_animations, tap};

    for size in [(393, 852), (320, 568)] {
        let mut rt = scene(Category::Appearance, true, size, 1, false, true);
        let original = rt.state.settings.theme;
        theme_query(&mut rt);
        settle_animations(&mut rt);
        tap(&mut rt, "palette-cancel", 0.1);
        settle_animations(&mut rt);
        assert!(rt.state.settings_open && !rt.state.palette_open);
        assert_eq!(rt.state.settings.theme, original);

        theme_query(&mut rt);
        settle_animations(&mut rt);
        tap(&mut rt, "palette-row-0", 0.3);
        settle_animations(&mut rt);
        assert!(rt.state.settings_open && !rt.state.palette_open);
        assert_eq!(rt.state.settings.theme, crate::theme::find("nord"));
    }
}
