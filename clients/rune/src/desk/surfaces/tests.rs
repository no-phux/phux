use super::*;
use crate::keys::Shortcut;
use rune::{Env, Key, KeyEvent, Mods, Runtime};

fn runtime(phone: bool) -> Runtime<Desk> {
    let mut desk = crate::test_support::settings_window().with_phone(phone);
    desk.settings_open = false;
    let mut rt =
        crate::test_support::runtime(desk, crate::ui::view, (900.0, 700.0), Env::new(true, 1.0));
    rt.on_key = Some(Desk::key);
    rt
}

#[test]
fn settings_above_a_scene_owns_input_and_leaves_the_scene_on_dismissal() {
    for phone in [false, true] {
        let mut rt = runtime(phone);
        rt.update(|desk, tx| {
            desk.shortcut(Shortcut::Reef, tx);
            desk.shortcut(Shortcut::Settings, tx);
        });
        rt.frame(0.0);
        assert_eq!(rt.state.modal(), Some(Modal::Settings));
        assert_eq!(rt.state.surfaces().next_back(), Some(Surface::Settings));
        assert!(rt.find("settings-close").is_some());
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Mods::default(),
        });
        rt.frame(0.1);
        assert!(!rt.state.settings_open);
        assert_eq!(rt.state.playground, Some(Playground::Reef));
        assert_eq!(rt.state.modal(), Some(Modal::Reef));
    }
}

#[test]
fn every_playground_row_is_in_the_enum_s_order() {
    for (at, scene) in Playground::ALL.into_iter().enumerate() {
        assert_eq!(scene.playground as usize, at);
        assert_eq!(scene.playground.scene().modal, scene.modal);
    }
}

#[test]
fn every_playground_transition_has_one_owner() {
    let open = Playground::ALL.map(|scene| (scene.playground, scene.toggle));
    for (first, open_first) in open {
        for (second, open_second) in open {
            let mut rt = runtime(false);
            rt.update(|desk, _| {
                open_first(desk);
                open_second(desk);
            });
            let expected = (first != second).then_some(second);
            assert_eq!(rt.state.playground, expected);
            assert_eq!(
                rt.state
                    .surfaces()
                    .filter(|s| matches!(s, Surface::Playground(_)))
                    .count(),
                usize::from(expected.is_some())
            );
        }
    }
}

#[test]
fn phone_palette_and_navigation_use_the_same_foreground_order_as_painting() {
    let mut rt = runtime(true);
    rt.update(|desk, _| {
        desk.open_phone_sessions();
        desk.toggle_palette();
    });
    rt.frame(0.0);
    assert!(rt.find("phone-navigation-page").is_some());
    assert_eq!(rt.state.modal(), Some(Modal::Palette));
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    rt.frame(0.1);
    assert!(!rt.state.palette_open);
    assert_eq!(rt.state.modal(), Some(Modal::PhoneNavigation));
}

#[test]
fn toasts_paint_under_a_menu_and_hide_behind_the_inbox() {
    let mut desk = Desk::with_preferences(
        &crate::launch::Resolved::offline("toasts"),
        None,
        rune::prefs::Prefs::memory(),
    );
    desk.say(super::super::NoticeKind::Info, "Copied");
    desk.pointer.menu = Some(rune::PointerPress { x: 10.0, y: 20.0 });
    let up: Vec<_> = desk.surfaces().collect();
    assert_eq!(up, [Surface::Toasts, Surface::ContextMenu]);
    assert_eq!(Surface::Toasts.modal(), None, "never the keyboard's");
    assert_eq!(desk.foreground(), Some(Modal::ContextMenu));
    desk.pointer.menu = None;
    desk.inbox.open = true;
    assert_eq!(desk.toasts_surface(), None, "the footer says it");
}

#[test]
fn raw_recipe_review_owns_pointer_and_keyboard_without_becoming_a_blanket_confirmation() {
    let mut rt = runtime(false);
    rt.update(|desk, _| {
        desk.raw_relaunch.document =
            Some("{\"operation\":\"exact\",\"recipe\":{\"argv\":[\"untrusted\"]}}".into());
    });
    rt.frame(0.0);
    assert_eq!(rt.state.modal(), Some(Modal::RawRelaunch));
    assert!(Modal::RawRelaunch.takes_pointer());
    assert!(!Modal::RawRelaunch.allows(Shortcut::Paste));
    assert!(!Modal::RawRelaunch.allows(Shortcut::ReviewRawRelaunch));
    assert!(rt.find("raw-relaunch-review").is_some());
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    rt.frame(0.1);
    assert!(
        rt.state.raw_relaunch.open(),
        "Return never silently approves an unreviewed operation"
    );
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    rt.frame(0.2);
    assert!(!rt.state.raw_relaunch.open());
}
