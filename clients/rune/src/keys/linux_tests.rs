//! The chord tests for Linux, twins of the macOS ones in `keys.rs`: the app's
//! chords all carry Ctrl+Shift here, so the bare Ctrl chords stay terminal input.

use rune::{Key, Mods, PhysicalKeyCode};

use super::*;

fn m(f: impl FnOnce(&mut Mods)) -> Mods {
    let mut mods = Mods::default();
    f(&mut mods);
    mods
}

/// Ctrl and Shift held, as Rune reports them off macOS (`cmd` is Ctrl).
fn ctrl_shift(f: impl FnOnce(&mut Mods)) -> Mods {
    m(|m| {
        m.cmd = true;
        m.ctrl = true;
        m.shift = true;
        f(m);
    })
}

/// Off macOS the app's chords all carry Shift, so the bare Ctrl chords a
/// shell and its editors live on (^C ^W ^F ^V ^T) reach the terminal.
#[test]
fn linux_plain_ctrl_chords_are_terminal_input() {
    let ctrl = m(|m| {
        m.cmd = true;
        m.ctrl = true;
    });
    for c in ['c', 'w', 'f', 'v', 't', 'g'] {
        let physical = physical_code(c);
        assert_eq!(shortcut(&Key::Command(c), ctrl, physical), None, "^{c}");
        let Some(Typed::Key(event)) = typed(&Key::Command(c), ctrl, Some(c), physical, false)
        else {
            panic!("^{c} is a key atom for the terminal");
        };
        assert_eq!(event.key, physical_key_for_char(c));
        assert!(event.mods.contains(ModSet::CTRL), "^{c}");
    }
}

#[test]
fn linux_chords_stay_exact_with_other_modifiers() {
    let f = Some(PhysicalKeyCode::KeyF);
    // Super belongs to the compositor (Omarchy binds it); a held Super
    // or an extra Alt is not the app's Find.
    assert_eq!(
        shortcut(&Key::Command('F'), ctrl_shift(|m| m.logo = true), f),
        None
    );
    assert_eq!(
        shortcut(&Key::Command('F'), ctrl_shift(|m| m.alt = true), f),
        None
    );
}

/// A key is named by what its layout types: on Dvorak C is on the US I key, on
/// AZERTY Z is on the US W key. AZERTY's digit keys type symbols and a
/// Cyrillic layout types no Latin letters, so those go by position.
#[test]
fn chords_follow_the_label_on_other_layouts() {
    use PhysicalKeyCode as P;
    let action = |c, base, at| {
        event_chord(&Key::Command(c), ctrl_shift(|_| ()), Some(base), Some(at))
            .and_then(commands::action_of)
    };
    let us = |c, at| action(c, c.to_ascii_lowercase(), at);
    let copy = Some(Shortcut::Copy);
    assert_eq!(us('C', P::KeyC), copy, "US");
    assert_eq!(us('C', P::KeyI), copy, "Dvorak");
    assert_ne!(us('J', P::KeyC), copy, "Dvorak J sits on the US C key");
    assert_eq!(action('С', 'с', P::KeyC), copy, "Russian");
    assert_eq!(action('1', '&', P::Digit1), us('!', P::Digit1), "AZERTY 1");

    let ctrl = m(|m| {
        m.cmd = true;
        m.ctrl = true;
    });
    for (c, at, sent) in [
        ('c', P::KeyI, 'c'),
        ('z', P::KeyW, 'z'),
        ('a', P::KeyQ, 'a'),
        ('z', P::KeyY, 'z'),
        ('с', P::KeyC, 'c'),
        ('&', P::Digit1, '1'),
    ] {
        let Some(Typed::Key(event)) = typed(&Key::Command(c), ctrl, Some(c), Some(at), false)
        else {
            panic!("Ctrl-{c} is a key atom for the terminal");
        };
        assert_eq!(event.key, physical_key_for_char(sent), "Ctrl-{c}");
        assert_eq!(event.unshifted_codepoint, Some(u32::from(sent)));
    }
}

const fn physical_code(c: char) -> Option<PhysicalKeyCode> {
    Some(match c {
        'c' => PhysicalKeyCode::KeyC,
        'w' => PhysicalKeyCode::KeyW,
        'f' => PhysicalKeyCode::KeyF,
        'v' => PhysicalKeyCode::KeyV,
        't' => PhysicalKeyCode::KeyT,
        'g' => PhysicalKeyCode::KeyG,
        _ => return None,
    })
}
