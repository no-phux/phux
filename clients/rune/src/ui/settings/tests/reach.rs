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

#[test]
fn tab_reaches_a_settings_switch_with_keyboard_navigation_off() {
    let mut rt = window(true);
    rt.update(|d, _| {
        d.settings_ui.query = rune::TextEdit::new("smooth scrolling");
        d.focus_settings_search();
    });
    rt.frame(0.0);
    let was = rt.state.settings.smooth_scroll;
    tab_to(&mut rt, "set-smooth-scroll");
    rt.key(plain(Key::Text(" ".into())));
    rt.frame(0.0);
    assert_eq!(rt.state.settings.smooth_scroll, !was, "Space flips it");
}
