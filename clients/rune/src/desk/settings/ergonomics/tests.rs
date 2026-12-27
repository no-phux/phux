use super::super::Settings;
use crate::desk::Desk;
use crate::launch::Resolved;

fn desk_with(saved: Option<bool>, phone: bool) -> Desk {
    let mut prefs = rune::prefs::Prefs::memory();
    if let Some(on) = saved {
        prefs
            .set("session_actions", &on)
            .expect("memory prefs save");
    }
    Desk::with_preferences(&Resolved::offline("test window"), None, prefs).with_phone(phone)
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
    assert!(!desk.session_actions(), "desktop default off");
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
    assert_eq!(saved.session_actions, Some(true));
    assert!(!saved.session_indicators);
    assert!(saved.square_phone_corners);
}

#[test]
fn session_actions_default_off_on_desktop_and_on_for_phones_unless_saved() {
    let desktop = desk_with(None, false);
    assert_eq!(desktop.settings.session_actions, None);
    assert!(!desktop.session_actions());

    let phone = desk_with(None, true);
    assert_eq!(phone.settings.session_actions, None);
    assert!(phone.session_actions());

    // A phone latched on after construction, as fixtures do, gets the phone
    // default without a saved preference.
    let mut simulated = crate::test_support::window();
    simulated.phone = Some(crate::desk::phone::Phone::default());
    assert!(simulated.session_actions());
    simulated.toggle_session_actions();
    assert!(!simulated.session_actions());
    assert_eq!(simulated.prefs.get::<bool>("session_actions"), Some(false));

    for phone in [false, true] {
        assert!(
            !desk_with(Some(false), phone).session_actions(),
            "a saved off wins on phone={phone}"
        );
        assert!(
            desk_with(Some(true), phone).session_actions(),
            "a saved on wins on phone={phone}"
        );
    }

    let mut phone = desk_with(None, true);
    phone.toggle_session_actions();
    assert!(!phone.session_actions(), "a phone can turn them off");
    assert_eq!(phone.settings.session_actions, Some(false));
    assert_eq!(phone.prefs.get::<bool>("session_actions"), Some(false));

    let mut desktop = desk_with(None, false);
    desktop.toggle_session_actions();
    assert!(desktop.session_actions(), "a desktop can keep them visible");
    assert_eq!(desktop.prefs.get::<bool>("session_actions"), Some(true));
}

#[test]
fn liquid_glass_saves_and_respects_managed_configuration() {
    let mut desk = crate::test_support::window();
    for expected in [40, 70, 100, 0] {
        desk.set_glass(expected);
        assert_eq!(desk.settings.glass, expected);
        assert_eq!(Settings::load(&desk.prefs).glass, expected);
    }
    desk.file.glass = Some(40);
    desk.set_glass(40);
    assert_eq!(
        desk.settings.glass, 0,
        "a file-managed choice cannot be overwritten"
    );
}
