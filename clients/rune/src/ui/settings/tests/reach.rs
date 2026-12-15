//! Every setting changes from the keyboard with macOS Keyboard navigation
//! (Full Keyboard Access) off: Tab reaches Settings' controls, and the
//! palette lists each setting with its value.

use rune::{Env, Key, Runtime};

use crate::desk::Desk;
use crate::keys::plain;
use crate::test_support::live;

fn window(settings: bool) -> Runtime<Desk> {
    let mut desk = crate::test_support::window();
    desk.settings_open = settings;
    let mut rt = live::live(desk, (900.0, 700.0), Env::new(true, 1.0));
    rt.set_full_keyboard_access(false);
    rt.frame(0.0);
    rt
}

fn focused(rt: &Runtime<Desk>) -> Option<String> {
    rt.elements().into_iter().find(|e| e.focused)?.key
}

/// Press Tab until `key` has focus, past the search field's clear button.
fn tab_to(rt: &mut Runtime<Desk>, key: &str) {
    for _ in 0..4 {
        if focused(rt).as_deref() == Some(key) {
            return;
        }
        rt.key(plain(Key::Tab));
        rt.frame(0.0);
    }
    assert_eq!(focused(rt).as_deref(), Some(key));
}

fn type_text(rt: &mut Runtime<Desk>, text: &str) {
    rt.frame(0.0);
    for c in text.chars() {
        rt.key(plain(Key::Text(c.to_string())));
        rt.frame(0.0);
    }
    assert_eq!(rt.state.palette_query.text, text);
}

#[test]
fn tab_reaches_a_settings_switch_with_keyboard_navigation_off() {
    let mut rt = window(true);
    rt.update(|d, _| {
        d.settings_ui.query = rune::TextEdit::new("copy on select");
        d.focus_settings_search();
    });
    rt.frame(0.0);
    let was = rt.state.settings.copy_on_select;
    tab_to(&mut rt, "set-copy-select");
    rt.key(plain(Key::Text(" ".into())));
    rt.frame(0.0);
    assert_eq!(rt.state.settings.copy_on_select, !was, "Space flips it");
}

#[test]
fn the_palette_flips_a_setting_and_says_its_value() {
    let mut rt = window(false);
    let was = rt.state.settings.copy_on_select;
    live::press(&mut rt, crate::keys::Shortcut::Palette);
    type_text(&mut rt, "copy on select");
    let hits = rt.state.palette_hits();
    let top = hits
        .first()
        .map(|hit| (hit.item.title.as_str(), &hit.item.detail));
    assert_eq!(top.map(|(title, _)| title), Some("Copy on select"));
    let value = if was { "On" } else { "Off" };
    assert!(
        top.is_some_and(|(_, detail)| detail.starts_with(value)),
        "{top:?}"
    );
    rt.key(plain(Key::Enter));
    rt.frame(0.0);
    assert!(!rt.state.palette_open);
    assert_eq!(rt.state.settings.copy_on_select, !was);
}

#[test]
fn the_palette_opens_settings_at_a_menu_setting() {
    let mut rt = window(false);
    live::press(&mut rt, crate::keys::Shortcut::Palette);
    type_text(&mut rt, "density");
    rt.key(plain(Key::Enter));
    rt.frame(0.0);
    assert!(rt.state.settings_open);
    assert_eq!(rt.state.settings_ui.query.text, "Density");
    tab_to(&mut rt, "settings-density");
}

#[test]
fn the_palette_finds_a_setting_by_a_keyword_and_not_by_scattered_letters() {
    let mut rt = window(false);
    live::press(&mut rt, crate::keys::Shortcut::Palette);
    type_text(&mut rt, "clipboard");
    let titles = |rt: &Runtime<Desk>| -> Vec<String> {
        (rt.state.palette_hits().into_iter())
            .filter(|hit| hit.item.kind == "setting")
            .map(|hit| hit.item.title)
            .collect()
    };
    assert!(titles(&rt).contains(&"Copy on select".to_owned()));
    rt.update(|d, _| d.palette_query = rune::TextEdit::new("carg"));
    assert_eq!(titles(&rt), Vec::<String>::new());
}
