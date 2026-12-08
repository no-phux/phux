use super::*;
use crate::keys::Shortcut;
use crate::test_support::isolated_preferences;

/// An app for the registry: never run, so never on screen.
fn app() -> AppHandle<Desk> {
    rune::App::new(crate::app_spec(
        crate::DESKTOP_SIZE,
        crate::DESKTOP_MIN_SIZE,
    ))
    .handle()
}

/// The key of the window in front, as `front` finds it.
fn front_key() -> Option<String> {
    WINDOWS.with_borrow(|windows| Some(windows[front_index(windows)?].key.clone()))
}

fn keys() -> Vec<String> {
    WINDOWS.with_borrow(|windows| windows.iter().map(|entry| entry.key.clone()).collect())
}

fn extra(key: &str) -> Desk {
    let mut desk = crate::test_support::window();
    desk.machines.extra = Some(key.to_owned());
    desk
}

#[test]
fn the_system_addresses_the_window_in_front_and_falls_back_when_it_closes() {
    assert!(front().is_none(), "nothing to act in yet");
    assert!(is_front(MAIN), "with none registered, any window speaks");
    register(MAIN, app());
    register("window-2", app());
    assert_eq!(
        front_key().as_deref(),
        Some(MAIN),
        "the first, until another is focused"
    );
    let mut second = extra("window-2");
    second.window_focus(true);
    assert_eq!(front_key().as_deref(), Some("window-2"));
    assert!(front().is_some());
    assert!(second.in_front());
    assert!(
        !crate::test_support::window().in_front(),
        "the main window is behind"
    );
    assert!(front_other("window-2").is_none(), "it acts itself");
    assert!(front_other(MAIN).is_some(), "the main window hands it on");
    // Focus leaving keeps the order: the window last focused stays in front.
    second.window_focus(false);
    assert_eq!(front_key().as_deref(), Some("window-2"));
    second.window_closed(&mut Tx::default());
    assert_eq!(keys(), [MAIN], "a closed window is gone");
    assert_eq!(front_key().as_deref(), Some(MAIN));
}

#[test]
fn only_the_main_window_closing_last_ends_the_app() {
    let main = crate::test_support::window();
    assert!(
        main.quits_at_close(false),
        "alone, with no quick terminal chord"
    );
    assert!(!main.quits_at_close(true), "another window is still open");
    let second = extra("window-2");
    assert!(!second.quits_at_close(false), "the main window decides");
    assert!(!second.quits_at_close(true));
}

#[test]
fn only_the_main_window_posts_alerts_and_keeps_its_frame() {
    let main = crate::test_support::window();
    assert!(main.posts_alerts());
    assert_eq!(main.window_key(), MAIN);
    let second = extra("window-3");
    assert!(!second.posts_alerts(), "one poster, so no alert twice");
    assert_eq!(second.window_key(), "window-3");
}

#[test]
fn new_window_opens_another_keyed_window_beside_this_one() {
    register(MAIN, app());
    let mut desk = crate::test_support::window();
    desk.menu_command(Shortcut::NewWindow, &mut Tx::default());
    desk.menu_command(Shortcut::NewWindow, &mut Tx::default());
    let keys = keys();
    assert_eq!(keys, [MAIN, "window-2", "window-3"], "a fresh key each");
    for key in &keys[1..] {
        assert!(window(key).is_some(), "{key}: Rune's window handle kept");
    }
}

#[test]
fn a_phone_opens_no_other_window() {
    let mut desk = crate::test_support::window().with_phone(true);
    desk.new_window();
    assert!(keys().is_empty());
}

#[test]
fn a_new_windows_state_shows_a_new_session_on_the_same_machine() {
    isolated_preferences(
        "desk::windows::tests::a_new_windows_state_shows_a_new_session_on_the_same_machine",
        || {
            let opening = Opening {
                launch: Resolved::offline("new window"),
                machine: None,
                session: "rune-4".to_owned(),
                key: "window-2".to_owned(),
                size: (900.0, 600.0),
            };
            let me = app();
            let desk = Desk::extra_window(opening, me);
            assert_eq!(desk.machines.extra.as_deref(), Some("window-2"));
            assert_eq!(desk.launch.session.as_deref(), Some("rune-4"));
            assert_eq!(desk.machines.current, None);
            assert!(desk.machines.window.is_some(), "it opens itself");
            assert!(desk.quick.is_none() && desk.phone.is_none());
            assert!(!desk.posts_alerts());
            assert!((desk.window_w - 900.0 / desk.ui_zoom()).abs() < 0.01);
        },
    );
}
