use phux_protocol::input::key::{ModSet, PhysicalKey};

use super::*;

fn atom(typed: Option<Typed>) -> (PhysicalKey, ModSet) {
    match typed {
        Some(Typed::Key(event)) => (event.key, event.mods),
        other => panic!("expected a key atom, got {other:?}"),
    }
}

#[test]
fn a_letter_types_and_the_keyboard_shift_capitalizes_once() {
    let mut phone = Phone::default();
    assert_eq!(phone.take(&Soft::Char('a')), Some(Typed::Text("a".into())));
    phone.capital = true;
    assert_eq!(phone.take(&Soft::Char('a')), Some(Typed::Text("A".into())));
    assert_eq!(phone.take(&Soft::Char('a')), Some(Typed::Text("a".into())));
}

#[test]
fn a_latched_ctrl_makes_a_chord_and_lets_go() {
    let mut phone = Phone {
        ctrl: true,
        ..Phone::default()
    };
    let (key, mods) = atom(phone.take(&Soft::Char('c')));
    assert_eq!(key, PhysicalKey::C);
    assert_eq!(mods, ModSet::CTRL);
    assert!(!phone.ctrl);
    assert_eq!(phone.take(&Soft::Char('c')), Some(Typed::Text("c".into())));
}

#[test]
fn alt_is_meta_and_shift_reaches_named_keys() {
    let mut phone = Phone {
        alt: true,
        ..Phone::default()
    };
    assert_eq!(atom(phone.take(&Soft::Char('b'))).1, ModSet::ALT);
    phone.shift = true;
    let (key, mods) = atom(phone.take(&Soft::Key(Key::Tab)));
    assert_eq!((key, mods), (PhysicalKey::Tab, ModSet::SHIFT));
}
