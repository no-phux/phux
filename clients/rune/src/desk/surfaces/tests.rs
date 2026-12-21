use super::*;
use crate::keys::Shortcut;
use rune::{Key, Runtime};

fn runtime(phone: bool) -> Runtime<Desk> {
    let mut desk = crate::test_support::settings_window().with_phone(phone);
    desk.settings_open = false;
    let mut rt = crate::test_support::app(desk, (900.0, 700.0), 1.0);
    rt.on_key = Some(Desk::key);
    rt
}

#[test]
fn settings_above_a_scene_owns_input_and_leaves_the_scene_on_dismissal() {
    for phone in [false, true] {
        let mut rt = runtime(phone);
        rt.update(|desk, tx| {
            desk.shortcut(Shortcut::Galaxy, tx);
            desk.shortcut(Shortcut::Settings, tx);
        });
        rt.frame(0.0);
        assert_eq!(rt.state.modal(), Some(Modal::Settings));
        assert_eq!(rt.state.surfaces().next_back(), Some(Surface::Settings));
        assert!(rt.find("settings-close").is_some());
        rt.key(crate::keys::plain(Key::Escape));
        rt.frame(0.1);
        assert!(!rt.state.settings_open);
        assert!(rt.state.galaxy.open);
        assert_eq!(rt.state.modal(), Some(Modal::Galaxy));
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn feature_dialogues_paint_and_receive_input_above_existing_terminal_popups() {
    feature_over_popup();
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn feature_over_popup() {
    let mut rt = runtime(false);
    rt.update(|desk, _| {
        assert!(desk.declared_popup(
            Some(1),
            "Existing terminal".into(),
            phux_client_runtime::control::SpawnRequest::default(),
        ));
        desk.plugins.diagnostics_open = true;
    });
    rt.frame(0.0);
    assert_eq!(
        rt.state.surfaces().collect::<Vec<_>>(),
        [Surface::Popup, Surface::FeatureSheet]
    );
    assert_eq!(rt.state.modal(), Some(Modal::FeatureSheet));
    assert!(rt.find("extension-diagnostics").is_some());
    rt.key(crate::keys::plain(Key::Escape));
    crate::test_support::drive::settle_animations(&mut rt);
    assert!(rt.find("extension-diagnostics").is_none());
    assert!(rt.find("popup").is_some());
    assert_eq!(rt.state.modal(), Some(Modal::Popup));
}

#[test]
fn toggling_the_galaxy_opens_and_closes_its_one_surface() {
    let mut rt = runtime(false);
    let surfaces = |desk: &Desk| desk.surfaces().filter(|s| *s == Surface::Galaxy).count();
    rt.update(|desk, _| desk.toggle_galaxy());
    assert_eq!(surfaces(&rt.state), 1);
    rt.update(|desk, _| desk.toggle_galaxy());
    assert_eq!(surfaces(&rt.state), 0);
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
    rt.key(crate::keys::plain(Key::Escape));
    rt.frame(0.1);
    assert!(!rt.state.palette_open);
    assert_eq!(rt.state.modal(), Some(Modal::PhoneNavigation));
}

#[test]
fn toasts_paint_under_a_menu_and_hide_behind_the_inbox() {
    let mut desk = crate::test_support::window();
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
        desk.raw_relaunch.summary = vec!["command: untrusted".into()];
    });
    rt.frame(0.0);
    // Plain lines first; the complete proposal waits behind Details.
    let shows = |rt: &rune::Runtime<Desk>, words: &str| {
        (rt.elements().iter()).any(|e| e.text.as_deref().is_some_and(|t| t.contains(words)))
    };
    assert!(shows(&rt, "command: untrusted"));
    assert!(!shows(&rt, "\"operation\""));
    rt.update(|desk, _| desk.raw_relaunch.details_shown = true);
    rt.frame(0.05);
    assert!(shows(&rt, "\"operation\""));
    assert_eq!(rt.state.modal(), Some(Modal::RawRelaunch));
    assert!(Modal::RawRelaunch.takes_pointer());
    assert!(!Modal::RawRelaunch.allows(Shortcut::Paste));
    assert!(!Modal::RawRelaunch.allows(Shortcut::ReviewRawRelaunch));
    assert!(rt.find("raw-relaunch-review").is_some());
    rt.key(crate::keys::plain(Key::Enter));
    rt.frame(0.1);
    assert!(
        rt.state.raw_relaunch.open(),
        "Return never silently approves an unreviewed operation"
    );
    rt.key(crate::keys::plain(Key::Escape));
    rt.frame(0.2);
    assert!(!rt.state.raw_relaunch.open());
}
