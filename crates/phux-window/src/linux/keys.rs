//! Keys, as a Wayland keyboard of our own has them.
//!
//! The keyboard is American, and what a person types is what counts: their
//! layout was applied where they sit. A character that this keyboard does not
//! have gets one of its spare keys.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};

/// A key by its number in the kernel (`KEY_A` is 30).
type Code = u32;

/// The first number of a key in a keymap is this much higher.
const ABOVE: Code = 8;

/// Keys with a character, and with the one that Shift gives.
const TYPES: [(Code, &str); 4] = [
    (2, "1!2@3#4$5%6^7&8*9(0)-_=+"),
    (16, "qQwWeErRtTyYuUiIoOpP[{]}"),
    (30, "aAsSdDfFgGhHjJkKlL;:'\"`~"),
    // 42 is the left Shift.
    (43, "\\|zZxXcCvVbBnNmM,<.>/?"),
];

/// Every other key, and what it is to a program.
const NAMED: [(PhysicalKey, Code, &str); 61] = [
    (PhysicalKey::Escape, 1, "Escape"),
    (PhysicalKey::Backspace, 14, "BackSpace"),
    (PhysicalKey::Tab, 15, "Tab, ISO_Left_Tab"),
    (PhysicalKey::Enter, 28, "Return"),
    (PhysicalKey::ControlLeft, CTRL, "Control_L"),
    (PhysicalKey::ShiftLeft, 42, "Shift_L"),
    (PhysicalKey::ShiftRight, 54, "Shift_R"),
    (PhysicalKey::NumpadMultiply, 55, "KP_Multiply"),
    (PhysicalKey::AltLeft, 56, "Alt_L"),
    (PhysicalKey::Space, 57, "space"),
    (PhysicalKey::CapsLock, 58, "Caps_Lock"),
    (PhysicalKey::F1, 59, "F1"),
    (PhysicalKey::F2, 60, "F2"),
    (PhysicalKey::F3, 61, "F3"),
    (PhysicalKey::F4, 62, "F4"),
    (PhysicalKey::F5, 63, "F5"),
    (PhysicalKey::F6, 64, "F6"),
    (PhysicalKey::F7, 65, "F7"),
    (PhysicalKey::F8, 66, "F8"),
    (PhysicalKey::F9, 67, "F9"),
    (PhysicalKey::F10, 68, "F10"),
    (PhysicalKey::NumLock, 69, "Num_Lock"),
    (PhysicalKey::ScrollLock, 70, "Scroll_Lock"),
    (PhysicalKey::Numpad7, 71, "KP_7"),
    (PhysicalKey::Numpad8, 72, "KP_8"),
    (PhysicalKey::Numpad9, 73, "KP_9"),
    (PhysicalKey::NumpadSubtract, 74, "KP_Subtract"),
    (PhysicalKey::Numpad4, 75, "KP_4"),
    (PhysicalKey::Numpad5, 76, "KP_5"),
    (PhysicalKey::Numpad6, 77, "KP_6"),
    (PhysicalKey::NumpadAdd, 78, "KP_Add"),
    (PhysicalKey::Numpad1, 79, "KP_1"),
    (PhysicalKey::Numpad2, 80, "KP_2"),
    (PhysicalKey::Numpad3, 81, "KP_3"),
    (PhysicalKey::Numpad0, 82, "KP_0"),
    (PhysicalKey::NumpadDecimal, 83, "KP_Decimal"),
    (PhysicalKey::F11, 87, "F11"),
    (PhysicalKey::F12, 88, "F12"),
    (PhysicalKey::NumpadEnter, 96, "KP_Enter"),
    (PhysicalKey::ControlRight, 97, "Control_R"),
    (PhysicalKey::NumpadDivide, 98, "KP_Divide"),
    (PhysicalKey::PrintScreen, 99, "Print"),
    (PhysicalKey::AltRight, 100, "Alt_R"),
    (PhysicalKey::Home, 102, "Home"),
    (PhysicalKey::ArrowUp, 103, "Up"),
    (PhysicalKey::PageUp, 104, "Prior"),
    (PhysicalKey::ArrowLeft, 105, "Left"),
    (PhysicalKey::ArrowRight, 106, "Right"),
    (PhysicalKey::End, 107, "End"),
    (PhysicalKey::ArrowDown, 108, "Down"),
    (PhysicalKey::PageDown, 109, "Next"),
    (PhysicalKey::Insert, 110, "Insert"),
    (PhysicalKey::Delete, 111, "Delete"),
    (PhysicalKey::NumpadEqual, 117, "KP_Equal"),
    (PhysicalKey::Pause, 119, "Pause"),
    (PhysicalKey::MetaLeft, 125, "Super_L"),
    (PhysicalKey::MetaRight, 126, "Super_R"),
    (PhysicalKey::ContextMenu, 127, "Menu"),
    (PhysicalKey::Copy, 133, "XF86Copy"),
    (PhysicalKey::Paste, 135, "XF86Paste"),
    (PhysicalKey::Cut, 137, "XF86Cut"),
];

const CTRL: Code = 29;

/// F13 through F24 are unused here and have physical keys in Chromium. It
/// drops unknown codes (such as `KEY_SETUP`, 141) even with an XKB symbol.
const SPARE: std::ops::RangeInclusive<Code> = 183..=194;

/// What the keyboard is to do, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Act {
    /// It is another keyboard from now on.
    Keymap(String),
    /// These modifiers are held, as xkb counts them.
    Mods(u32),
    /// This key goes down, or comes up.
    Key(Code, bool),
}

/// The keyboard: what is held, and which characters it has.
#[derive(Debug, Default)]
pub(crate) struct Keyboard {
    spare: Vec<char>,
    held: BTreeMap<PhysicalKey, Code>,
}

/// The modifiers as xkb counts them.
fn mask(mods: ModSet) -> u32 {
    let bits = [
        (ModSet::SHIFT, 1),
        (ModSet::CTRL, 4),
        (ModSet::ALT, 8),
        (ModSet::SUPER, 64),
    ];
    let held = bits.iter().filter(|(of, _)| mods.contains(*of));
    held.map(|(_, bit)| bit).sum()
}

/// Each key with characters: its number, and what it types.
fn typing() -> impl Iterator<Item = (Code, char, char)> {
    TYPES.iter().flat_map(|(first, chars)| {
        let mut chars = chars.chars();
        let pairs = std::iter::from_fn(move || chars.next().zip(chars.next()));
        (*first..)
            .zip(pairs)
            .map(|(code, (plain, shifted))| (code, plain, shifted))
    })
}

/// The key of an American keyboard that has `c`, and whether with Shift.
fn on_keyboard(c: char) -> Option<(Code, bool)> {
    match c {
        ' ' => return Some((57, false)),
        '\n' | '\r' => return Some((28, false)),
        '\t' => return Some((15, false)),
        _ => {}
    }
    let mut keys = typing();
    keys.find_map(|(code, plain, shifted)| {
        (c == plain || c == shifted).then_some((code, c == shifted))
    })
}

/// The key by its place.
fn place(key: PhysicalKey) -> Option<Code> {
    if let Some((_, code, _)) = NAMED.iter().find(|(named, ..)| *named == key) {
        return Some(*code);
    }
    let typed = match key {
        PhysicalKey::Backquote => '`',
        PhysicalKey::Backslash => '\\',
        PhysicalKey::BracketLeft => '[',
        PhysicalKey::BracketRight => ']',
        PhysicalKey::Comma => ',',
        PhysicalKey::Equal => '=',
        PhysicalKey::Minus => '-',
        PhysicalKey::Period => '.',
        PhysicalKey::Quote => '\'',
        PhysicalKey::Semicolon => ';',
        PhysicalKey::Slash => '/',
        // `A` and `Digit1`.
        _ => format!("{key:?}")
            .strip_prefix("Digit")
            .map_or_else(
                || {
                    let name = format!("{key:?}");
                    (name.len() == 1).then(|| name.to_ascii_lowercase())
                },
                |digit| Some(digit.to_owned()),
            )?
            .chars()
            .next()?,
    };
    on_keyboard(typed).map(|(code, _)| code)
}

impl Keyboard {
    /// The keymap as it is now.
    pub(crate) fn keymap(&self) -> String {
        let mut names = String::new();
        let mut keys = String::new();
        let mut key = |code: Code, types: &str| {
            let _ = writeln!(names, "<K{code}> = {};", code + ABOVE);
            let _ = writeln!(keys, "key <K{code}> {{ [ {types} ] }};");
        };
        for (code, plain, shifted) in typing() {
            // By its letters, so that Caps Lock knows them.
            let name = |c: char| {
                if c.is_ascii_alphabetic() {
                    c.to_string()
                } else {
                    symbol(c)
                }
            };
            key(code, &format!("{}, {}", name(plain), name(shifted)));
        }
        for (_, code, name) in &NAMED {
            key(*code, name);
        }
        for (code, c) in SPARE.zip(&self.spare) {
            key(code, &symbol(*c));
        }
        format!(
            "xkb_keymap {{\n\
             xkb_keycodes \"phux\" {{\nminimum = 8;\nmaximum = 255;\n{names}}};\n\
             xkb_types \"phux\" {{ include \"complete\" }};\n\
             xkb_compatibility \"phux\" {{ include \"complete\" }};\n\
             xkb_symbols \"phux\" {{\n{keys}\
             modifier_map Shift {{ <K42>, <K54> }};\n\
             modifier_map Lock {{ <K58> }};\n\
             modifier_map Control {{ <K29>, <K97> }};\n\
             modifier_map Mod1 {{ <K56>, <K100> }};\n\
             modifier_map Mod2 {{ <K69> }};\n\
             modifier_map Mod4 {{ <K125>, <K126> }};\n\
             }};\n}};\n"
        )
    }

    /// The key that types `c`. One that this keyboard has not had is put on it.
    fn key_of(&mut self, c: char, acts: &mut Vec<Act>) -> (Code, bool) {
        if let Some(there) = on_keyboard(c) {
            return there;
        }
        let at = self.spare.iter().position(|spare| *spare == c);
        let at = at.unwrap_or_else(|| {
            if self.spare.len() == SPARE.count() {
                self.spare.clear();
            }
            self.spare.push(c);
            acts.push(Act::Keymap(self.keymap()));
            self.spare.len() - 1
        });
        (SPARE.clone().nth(at).unwrap_or(*SPARE.start()), false)
    }

    /// Type `text`, whatever else is held.
    pub(crate) fn types(&mut self, text: &str) -> Vec<Act> {
        let mut acts = Vec::new();
        for c in text.chars() {
            if c.is_control() && !matches!(c, '\n' | '\r' | '\t') {
                continue;
            }
            let (code, shift) = self.key_of(c, &mut acts);
            acts.extend([
                Act::Mods(u32::from(shift)),
                Act::Key(code, true),
                Act::Key(code, false),
            ]);
        }
        if !acts.is_empty() {
            acts.push(Act::Mods(0));
        }
        acts
    }

    /// A key that went down, stayed there or came up.
    pub(crate) fn did(&mut self, event: &KeyEvent) -> Vec<Act> {
        let mut acts = Vec::new();
        let was = self.held.remove(&event.key);
        if event.action == KeyAction::Release {
            acts.extend(was.map(|code| Act::Key(code, false)));
            acts.push(Act::Mods(mask(event.mods)));
            return acts;
        }
        // Whoever sees it repeats the key, so the program must not. One that
        // never says that a key came up says it with the next press.
        acts.extend(was.map(|code| Act::Key(code, false)));
        let own = event.mods.difference(event.consumed_mods);
        let holds = own.intersects(ModSet::CTRL.union(ModSet::ALT).union(ModSet::SUPER));
        let text = event.text.as_deref().filter(|_| !holds);
        let mut chars = text.unwrap_or_default().chars();
        let (first, more) = (chars.next(), chars.as_str());
        if !more.is_empty() {
            acts.extend(self.types(text.unwrap_or_default()));
            return acts;
        }
        let first = first.filter(|_| !matches!(event.key, PhysicalKey::Enter | PhysicalKey::Tab));
        let named = NAMED.iter().any(|(named, ..)| *named == event.key);
        // What it is without modifiers, so that Ctrl+A is that of their layout.
        let plain = event.unshifted_codepoint.and_then(char::from_u32);
        let plain = plain.filter(|c| on_keyboard(*c).is_some() && !named);
        let (code, mods) = if let Some(c) = first.filter(|_| !named) {
            let (code, shift) = self.key_of(c, &mut acts);
            (code, u32::from(shift))
        } else {
            let code = plain.and_then(on_keyboard).map(|(code, _)| code);
            let Some(code) = code.or_else(|| place(event.key)) else {
                return acts;
            };
            (code, mask(event.mods))
        };
        self.held.insert(event.key, code);
        acts.extend([Act::Mods(mods), Act::Key(code, true)]);
        acts
    }

    /// These modifiers are held, for what the pointer does.
    pub(crate) fn holds(mods: ModSet) -> Act {
        Act::Mods(mask(mods))
    }

    /// Ctrl and this letter, down and up.
    pub(crate) fn chord(letter: char) -> Vec<Act> {
        let Some((code, _)) = on_keyboard(letter) else {
            return Vec::new();
        };
        vec![
            Act::Key(CTRL, true),
            Act::Mods(mask(ModSet::CTRL)),
            Act::Key(code, true),
            Act::Key(code, false),
            Act::Key(CTRL, false),
            Act::Mods(0),
        ]
    }

    pub(crate) fn is_held(&self) -> bool {
        !self.held.is_empty()
    }

    /// Let go of all that is held.
    pub(crate) fn rest(&mut self) -> Vec<Act> {
        let held = std::mem::take(&mut self.held).into_values();
        let up = held.map(|code| Act::Key(code, false));
        up.chain([Act::Mods(0)]).collect()
    }
}

fn symbol(c: char) -> String {
    format!("U{:04X}", u32::from(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: PhysicalKey, mods: ModSet, text: Option<&str>) -> KeyEvent {
        KeyEvent {
            action: KeyAction::Press,
            key,
            mods,
            consumed_mods: ModSet::empty(),
            composing: false,
            text: text.map(str::to_owned),
            unshifted_codepoint: None,
        }
    }

    #[test]
    fn a_key_goes_by_what_it_types_and_not_by_where_it_is() {
        let mut keyboard = Keyboard::default();
        // The A of a French keyboard is where the American Q is.
        let a = keyboard.did(&press(PhysicalKey::Q, ModSet::empty(), Some("a")));
        assert_eq!(a, [Act::Mods(0), Act::Key(30, true)]);
        let mut held = press(PhysicalKey::Q, ModSet::CTRL, None);
        held.unshifted_codepoint = Some(u32::from('a'));
        let held = keyboard.did(&held);
        assert_eq!(
            held,
            [Act::Key(30, false), Act::Mods(4), Act::Key(30, true)]
        );
        assert_eq!(keyboard.rest(), [Act::Key(30, false), Act::Mods(0)]);
    }

    #[test]
    fn a_character_of_another_keyboard_gets_a_key_once() {
        let mut keyboard = Keyboard::default();
        let first = keyboard.types("é");
        assert!(matches!(&first[0], Act::Keymap(map) if map.contains("key <K183> { [ U00E9 ] }")));
        assert_eq!(first[1..3], [Act::Mods(0), Act::Key(183, true)]);
        assert_eq!(keyboard.types("é").len(), 4);
        let every = ('\u{4e00}'..).take(SPARE.count()).collect::<String>();
        let maps = keyboard.types(&every);
        let last = maps.iter().rev().find(|act| matches!(act, Act::Keymap(_)));
        assert!(matches!(last, Some(Act::Keymap(map)) if !map.contains("U00E9")));
    }

    #[test]
    fn every_key_has_a_number_of_its_own() {
        let mut all: Vec<Code> = typing().map(|(code, ..)| code).collect();
        all.extend(NAMED.iter().map(|(_, code, _)| *code));
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), count);
        assert!(all.iter().all(|code| !SPARE.contains(code)));
        assert_eq!(on_keyboard('M'), Some((50, true)));
        assert_eq!(on_keyboard('/'), Some((53, false)));
        assert_eq!(on_keyboard('~'), Some((41, true)));
        assert_eq!(place(PhysicalKey::Digit7), Some(8));
        assert_eq!(place(PhysicalKey::Quote), Some(40));
        assert_eq!(place(PhysicalKey::F13), None);
    }
}
