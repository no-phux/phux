use super::user::Keymap;
use super::{Cap, Chord, Shortcut, command, id};
use std::collections::BTreeMap;

fn control_alt(key: char) -> Chord {
    Chord::ctrl(Cap::Char(key)).alt()
}

#[test]
fn native_aliases_reserve_the_same_portable_default_chord() {
    let mut keys = Keymap::new(
        &BTreeMap::from([("Control+Option+F".into(), "none".into())]),
        true,
    );
    keys.plugin_default("ctrl+alt+f", "example", "pick");
    assert!(keys.occupied().contains("ctrl+alt+f"));
    assert!(keys.plugin(control_alt('f')).is_none());
    assert!(keys.action(control_alt('f')).is_none());
}

#[test]
fn qualified_json_bindings_do_not_split_plugin_or_local_punctuation() {
    let qualified = serde_json::to_string(&("owner/with:punctuation", "pick/a:b + space")).unwrap();
    let keys = Keymap::new(
        &BTreeMap::from([("ctrl+alt+f".into(), format!("plugin:{qualified}"))]),
        true,
    );
    assert_eq!(
        keys.plugin(control_alt('f')),
        Some(&("owner/with:punctuation".into(), "pick/a:b + space".into()))
    );
    assert!(
        !keys
            .plugin_hint("owner/with:punctuation", "pick/a:b + space")
            .is_empty()
    );
}

#[test]
fn portable_super_default_and_native_command_alias_dispatch_identically() {
    let mut keys = Keymap::default();
    keys.plugin_default("alt+super+f", "example", "pick");
    let chord = Chord::cmd(Cap::Char('f')).alt();
    assert_eq!(keys.plugin(chord), Some(&("example".into(), "pick".into())));
    assert!(!keys.plugin_hint("example", "pick").is_empty());
}

#[test]
fn builtin_effective_display_and_dispatch_remove_a_rebound_default() {
    let old = command(Shortcut::NewTerminal).unwrap().chords()[0];
    let keys = Keymap::new(
        &BTreeMap::from([
            (old.accelerator(), "none".into()),
            ("ctrl+alt+x".into(), id(Shortcut::NewTerminal)),
        ]),
        true,
    );
    assert_eq!(keys.action(old), None);
    assert_eq!(keys.action(control_alt('x')), Some(Shortcut::NewTerminal));
    assert_eq!(keys.chords(Shortcut::NewTerminal), ["ctrl+alt+x"]);
    assert!(!keys.hint(Shortcut::NewTerminal).is_empty());
}

#[test]
fn defaults_off_and_window_replacement_remove_portable_keys_not_user_bindings() {
    let mut old = Keymap::default();
    old.plugin_default("ctrl+alt+f", "example", "pick");
    let replacement = Keymap::default();
    assert!(old.plugin(control_alt('f')).is_some());
    assert!(replacement.plugin(control_alt('f')).is_none());
    let mut explicit = Keymap::new(
        &BTreeMap::from([("ctrl+alt+p".into(), "plugin:example/pick".into())]),
        false,
    );
    explicit.plugin_default("ctrl+alt+f", "example", "pick");
    assert!(explicit.plugin(control_alt('f')).is_none());
    assert!(explicit.plugin(control_alt('p')).is_some());
    assert_eq!(
        explicit.action(command(Shortcut::Palette).unwrap().chords()[0]),
        Some(Shortcut::Palette)
    );
}
