use super::super::Settings;
use crate::desk::Desk;
use crate::launch::Resolved;

fn desk_with(saved: Option<bool>) -> Desk {
    let mut prefs = rune::prefs::Prefs::memory();
    if let Some(on) = saved {
        prefs
            .set("session_actions", &on)
            .expect("memory prefs save");
    }
    Desk::with_preferences(&Resolved::offline("test window"), None, prefs).with_phone(true)
}

#[test]
fn unknown_phone_style_keeps_the_classic_square_corner_preference() {
    let mut prefs = rune::prefs::Prefs::memory();
    prefs.set("phone_style", &"unknown").unwrap();
    prefs.set("square_phone_corners", &true).unwrap();
    let settings = Settings::load(&prefs);
    assert_eq!(settings.phone_style.id(), "classic");
    assert!(settings.square_phone_corners);
}

#[test]
fn ergonomics_preferences_are_saved_and_survive_the_config_overlay() {
    let mut desk = crate::test_support::window();
    assert!(desk.settings.pin_arrows);
    assert!(desk.settings.accessory_symbols);
    assert!(desk.settings.accessory_navigation);
    assert!(desk.session_actions());
    assert!(desk.settings.session_indicators);
    assert!(!desk.settings.square_phone_corners);
    desk.toggle_pin_arrows();
    desk.toggle_accessory_symbols();
    desk.toggle_accessory_navigation();
    desk.toggle_session_actions();
    desk.toggle_session_indicators();
    desk.toggle_square_phone_corners();
    let saved = Settings::load(&desk.prefs).over(&phux_config_core::RuneCfg::default());
    assert!(!saved.pin_arrows);
    assert!(!saved.accessory_symbols);
    assert!(!saved.accessory_navigation);
    assert_eq!(saved.session_actions, Some(false));
    assert!(!saved.session_indicators);
    assert!(saved.square_phone_corners);
}

#[test]
fn session_actions_are_on_unless_a_choice_is_saved() {
    for (saved, on) in [(None, true), (Some(false), false), (Some(true), true)] {
        assert_eq!(desk_with(saved).session_actions(), on, "{saved:?}");
    }
    let mut desk = desk_with(None);
    desk.toggle_session_actions();
    assert!(!desk.session_actions(), "they can be turned off");
    assert_eq!(desk.settings.session_actions, Some(false));
    assert_eq!(desk.prefs.get::<bool>("session_actions"), Some(false));
}
