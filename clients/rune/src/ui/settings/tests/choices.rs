//! Density, Font, Font features and Liquid Glass pick from a pop-up menu
//! with the current value checked, rather than stepping on each press.

use rune::{PopupEntry, PopupItem};

use super::{Action, Category, Desk, Runtime};
use crate::test_support::drive::settle_frames;

/// Settings open in a whole window at `category`, so the kit's layer mounts.
fn desktop(category: Category) -> Runtime<Desk> {
    let desk = crate::test_support::settings_window();
    let env = rune::Env::new(false, 1.0);
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, (1100.0, 720.0), env);
    rt.update(move |d, tx| {
        d.settings_category(category);
        tx.instant();
    });
    settle_frames(&mut rt, 3, 1.0);
    rt
}

fn press(rt: &mut Runtime<Desk>, key: &str) {
    assert!(rt.accessibility_action(key, Action::Click, None), "{key}");
    rt.frame(1.0);
}

fn items(rt: &Runtime<Desk>) -> Vec<PopupItem> {
    let menu = rt.popup_menu().expect("a pop-up menu");
    (menu.entries().iter())
        .filter_map(|entry| match entry {
            PopupEntry::Item(item) => Some(item.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn font_row_opens_a_picker_with_the_current_font_checked() {
    if !rune::popup_menu_supported() {
        return;
    }
    let mut rt = desktop(Category::Terminal);
    press(&mut rt, "settings-font");
    assert_eq!(rt.state.settings.font_family, "", "a press only opens");
    let items = items(&rt);
    assert_eq!(items.len(), crate::grid::FONT_CHOICES.len());
    let checked: Vec<_> = items.iter().filter(|i| i.is_checked()).collect();
    assert_eq!(checked.len(), 1);
    assert_eq!(checked[0].title(), "System");
    let menu = rt.popup_menu().unwrap();
    assert_eq!(menu.selected_id(), Some("system"), "opens over its value");
    let pick = crate::grid::FONT_CHOICES[2];
    rt.resolve_popup(Some(pick)).expect("an open menu");
    rt.frame(1.0);
    assert_eq!(rt.state.settings.font_family, pick);

    // A family prefs name that isn't listed is offered, checked.
    rt.update(|d, _| d.set_font("Iosevka"));
    press(&mut rt, "settings-font");
    let items = self::items(&rt);
    assert_eq!(items.len(), crate::grid::FONT_CHOICES.len() + 1);
    assert!(items.iter().any(|i| i.id() == "Iosevka" && i.is_checked()));
    rt.resolve_popup(Some("system")).expect("an open menu");
    rt.frame(1.0);
    assert_eq!(
        rt.state.settings.font_family, "",
        "System is the empty family"
    );
}

#[test]
fn density_and_glass_pick_any_value_in_one_press() {
    if !rune::popup_menu_supported() {
        return;
    }
    let mut rt = desktop(Category::Appearance);
    press(&mut rt, "settings-density");
    let titles: Vec<_> = items(&rt).iter().map(|i| i.title().to_owned()).collect();
    assert_eq!(titles, ["Comfortable", "Compact"]);
    rt.resolve_popup(Some("compact")).expect("an open menu");
    rt.frame(1.0);
    assert_eq!(rt.state.density_label(), "Compact");

    // Dismissed, nothing changes.
    press(&mut rt, "settings-density");
    rt.resolve_popup(None).expect("an open menu");
    rt.frame(1.0);
    assert_eq!(rt.state.density_label(), "Compact");

    if rt.find("settings-glass").is_some() {
        press(&mut rt, "settings-glass");
        let titles: Vec<_> = items(&rt).iter().map(|i| i.title().to_owned()).collect();
        assert_eq!(titles, ["Solid", "40%", "70%", "100%"]);
        rt.resolve_popup(Some("100")).expect("an open menu");
        rt.frame(1.0);
        assert_eq!(rt.state.settings.glass, 100, "the last step, one press");
    }
}

#[test]
fn font_features_pick_by_name() {
    if !rune::popup_menu_supported() {
        return;
    }
    let mut rt = desktop(Category::Terminal);
    press(&mut rt, "settings-font-features");
    assert!(
        items(&rt)
            .iter()
            .any(|i| i.id() == "Default" && i.is_checked())
    );
    rt.resolve_popup(Some("Stylistic set 2"))
        .expect("an open menu");
    rt.frame(1.0);
    assert_eq!(rt.state.settings.font_features, "'ss02' 1");
}

fn pick_kit(rt: &mut Runtime<Desk>, menu: &str, count: usize, title: &str) {
    settle_frames(rt, 3, 1.0);
    let rows: Vec<_> = (rt.elements().into_iter())
        .filter(|e| e.path.contains(menu) && e.role.starts_with("menuitem"))
        .collect();
    assert_eq!(rows.len(), count, "{rows:?}");
    let key = (rows.iter())
        .find(|e| e.label.as_deref() == Some(title))
        .and_then(|e| e.key.as_deref())
        .expect(title);
    let (x, y) = rt.find(key).expect("drawn");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle_frames(rt, 3, 1.0);
    assert_eq!(rt.state.settings_ui.choice_menu, None, "the pick closes it");
}

#[test]
fn phone_style_menu_changes_geometry_without_changing_colours() {
    let desk = crate::test_support::settings_window().with_phone(true);
    let env = rune::Env::new(true, 1.0);
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, (393.0, 852.0), env);
    rt.update(|d, tx| {
        d.settings_category(Category::Appearance);
        d.choose_theme(crate::theme::find("cyber-terminal"));
        tx.instant();
    });
    settle_frames(&mut rt, 3, 1.0);
    let classic = crate::ui::phone::page_look(&rt.state);
    for (title, id) in [("Angular", "angular"), ("Classic", "classic")] {
        rt.update(|d, _| d.settings_ui.choice_menu = Some("settings-style"));
        pick_kit(&mut rt, "settings-style-menu", 2, title);
        assert_eq!(rt.state.settings.phone_style.id(), id);
        let current = crate::ui::phone::page_look(&rt.state);
        assert_eq!(current.roles, classic.roles);
        assert_eq!(current.radius.md > 0.0, id == "classic");
    }
}

/// Without native pop-ups (Linux, the phone) the kit's menu opens at the
/// row, the current value checked, and a pick sets it and closes.
#[test]
fn without_native_popups_the_kit_menu_picks() {
    let mut rt = desktop(Category::Terminal);
    rt.update(|d, _| d.settings_ui.choice_menu = Some("settings-font"));
    let fonts = crate::grid::FONT_CHOICES;
    pick_kit(&mut rt, "settings-font-menu", fonts.len(), fonts[2]);
    assert_eq!(rt.state.settings.font_family, fonts[2]);
    if !rune::popup_menu_supported() {
        press(&mut rt, "settings-font");
        assert_eq!(rt.state.settings_ui.choice_menu, Some("settings-font"));
    }
}

#[test]
fn notification_corner_and_hover_switches_change_independently() {
    use phux_config_core::rune::NoticeCorner;

    let mut rt = desktop(Category::Appearance);
    rt.update(|_, tx| tx.scroll_into_view("set-tab-previews"));
    settle_frames(&mut rt, 3, 1.0);
    let mut expected = rt.state.settings.chrome;
    assert_eq!(expected.notice_corner, NoticeCorner::BottomRight);
    assert!(expected.hover_peek && expected.tab_previews);
    press(&mut rt, "settings-notice-corner");
    if rune::popup_menu_supported() {
        assert_eq!(rt.popup_menu().unwrap().selected_id(), Some("bottom-right"));
        rt.resolve_popup(Some("top-right")).expect("corner menu");
        rt.frame(1.0);
    } else {
        pick_kit(&mut rt, "settings-notice-corner-menu", 4, "Top right");
    }
    expected.notice_corner = NoticeCorner::TopRight;
    assert_eq!(rt.state.settings.chrome, expected);
    press(&mut rt, "set-hover-peek");
    expected.hover_peek = false;
    assert_eq!(rt.state.settings.chrome, expected);
    press(&mut rt, "set-tab-previews");
    expected.tab_previews = false;
    assert_eq!(rt.state.settings.chrome, expected);
}

/// Auto, Light and Dark are a Settings choice too, not only onboarding's:
/// Light picks a light theme, Auto follows the system again.
#[test]
fn colour_scheme_picks_auto_light_or_dark() -> Result<(), String> {
    let mut rt = desktop(Category::Appearance);
    if rt.find("settings-scheme").is_none() {
        return Err("no colour scheme row in Appearance".to_owned());
    }
    if !rune::popup_menu_supported() {
        return Ok(());
    }
    press(&mut rt, "settings-scheme");
    let titles: Vec<_> = items(&rt).iter().map(|i| i.title().to_owned()).collect();
    if titles != ["Auto", "Light", "Dark"] {
        return Err(format!("choices {titles:?}"));
    }
    rt.resolve_popup(Some("light"))
        .map_err(|e| format!("{e:?}"))?;
    rt.frame(1.0);
    if rt.state.settings.theme.is_none_or(|t| t.dark) {
        return Err("Light did not pick a light theme".to_owned());
    }
    press(&mut rt, "settings-scheme");
    rt.resolve_popup(Some("auto"))
        .map_err(|e| format!("{e:?}"))?;
    rt.frame(1.0);
    if rt.state.settings.theme.is_some() {
        return Err("Auto did not follow the system".to_owned());
    }
    Ok(())
}

/// Option as Meta is a choice: Off, Both, Left only or Right only.
#[cfg(target_os = "macos")]
#[test]
fn option_as_meta_picks_a_side() -> Result<(), Box<dyn std::error::Error>> {
    use phux_config_core::rune::OptionAsMeta;

    let mut rt = desktop(Category::Terminal);
    rt.update(|_, tx| tx.scroll_into_view("set-option-meta"));
    settle_frames(&mut rt, 3, 1.0);
    assert_eq!(rt.state.settings.option_as_meta, OptionAsMeta::Off);
    press(&mut rt, "set-option-meta");
    if rune::popup_menu_supported() {
        let menu = rt.popup_menu().ok_or("the Option menu")?;
        assert_eq!(menu.selected_id(), Some("Off"));
        rt.resolve_popup(Some("Left only"))
            .map_err(|e| format!("{e:?}"))?;
        rt.frame(1.0);
    } else {
        pick_kit(&mut rt, "set-option-meta-menu", 4, "Left only");
    }
    assert_eq!(rt.state.settings.option_as_meta, OptionAsMeta::Left);
    Ok(())
}
