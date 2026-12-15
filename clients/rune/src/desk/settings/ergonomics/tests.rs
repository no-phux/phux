use super::super::Settings;

#[test]
fn ergonomics_preferences_are_saved_and_survive_the_config_overlay() {
    let mut desk = crate::test_support::window();
    assert!(desk.settings.pin_arrows);
    assert!(desk.settings.accessory_symbols);
    assert!(desk.settings.accessory_navigation);
    assert!(desk.settings.session_actions);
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
    assert!(!saved.session_actions);
    assert!(!saved.session_indicators);
    assert!(saved.square_phone_corners);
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
