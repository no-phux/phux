//! Keys as a Mac counts them.

use std::collections::BTreeMap;

use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};
use phux_tile::typed;

/// How a Mac counts the keys: by their place on an American keyboard.
type Code = u16;

/// The keys that type something, from the first code on. A space is no key.
const TYPES: [(Code, &str); 3] = [
    (0, "asdfhgzxcv bqweryt123465=97-80]ou[ip"),
    (37, "lj'k;\\,/nm."),
    (50, "`"),
];
const SPACE: Code = 49;

const NAMED: [(PhysicalKey, Code); 28] = [
    (PhysicalKey::Enter, 36),
    (PhysicalKey::Tab, 48),
    (PhysicalKey::Backspace, 51),
    (PhysicalKey::Escape, 53),
    (PhysicalKey::NumpadEnter, 76),
    (PhysicalKey::F5, 96),
    (PhysicalKey::F6, 97),
    (PhysicalKey::F7, 98),
    (PhysicalKey::F3, 99),
    (PhysicalKey::F8, 100),
    (PhysicalKey::F9, 101),
    (PhysicalKey::F11, 103),
    (PhysicalKey::F10, 109),
    (PhysicalKey::F12, 111),
    (PhysicalKey::Home, 115),
    (PhysicalKey::PageUp, 116),
    (PhysicalKey::Delete, 117),
    (PhysicalKey::F4, 118),
    (PhysicalKey::End, 119),
    (PhysicalKey::F2, 120),
    (PhysicalKey::PageDown, 121),
    (PhysicalKey::F1, 122),
    (PhysicalKey::ArrowLeft, 123),
    (PhysicalKey::ArrowRight, 124),
    (PhysicalKey::ArrowDown, 125),
    (PhysicalKey::ArrowUp, 126),
    (PhysicalKey::Space, SPACE),
    (PhysicalKey::CapsLock, 57),
];

/// What the keyboard is to do, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Act {
    /// These are held, for what the pointer does.
    Holds(ModSet),
    /// A key goes down or comes up, with these held. What it types is `text`,
    /// and else what the person's keyboard has there.
    Key {
        code: Code,
        is_down: bool,
        held: ModSet,
        text: Option<String>,
    },
}

/// The keyboard: what is held.
#[derive(Debug, Default)]
pub(crate) struct Keyboard {
    held: BTreeMap<PhysicalKey, Code>,
}

fn on_keyboard(c: char) -> Option<Code> {
    if c == ' ' {
        return Some(SPACE);
    }
    TYPES.iter().find_map(|(first, chars)| {
        let at = chars.chars().position(|one| one == c)?;
        Some(first + Code::try_from(at).ok()?)
    })
}

fn place(key: PhysicalKey) -> Option<Code> {
    let named = NAMED.iter().find(|(named, _)| *named == key);
    let named = named.map(|(_, code)| *code);
    named.or_else(|| typed(key).and_then(on_keyboard))
}

const fn key(code: Code, is_down: bool, held: ModSet, text: Option<String>) -> Act {
    Act::Key {
        code,
        is_down,
        held,
        text,
    }
}

impl Keyboard {
    /// Type `text`, whatever else is held.
    #[expect(
        clippy::unused_self,
        reason = "on Linux a character gets a key of its own"
    )]
    pub(crate) fn types(&self, text: &str) -> Vec<Act> {
        let mut acts = Vec::new();
        for c in text.chars() {
            let (code, text) = match c {
                '\n' | '\r' => (36, None),
                '\t' => (48, None),
                c if c.is_control() => continue,
                c => (0, Some(c.to_string())),
            };
            acts.push(key(code, true, ModSet::empty(), text.clone()));
            acts.push(key(code, false, ModSet::empty(), text));
        }
        acts
    }

    /// A key that went down, stayed there or came up.
    pub(crate) fn did(&mut self, event: &KeyEvent) -> Vec<Act> {
        let mut acts = Vec::new();
        let was = self.held.remove(&event.key);
        acts.extend(was.map(|code| key(code, false, event.mods, None)));
        if event.action == KeyAction::Release {
            return acts;
        }
        let own = event.mods.difference(event.consumed_mods);
        let is_command = own.intersects(ModSet::CTRL.union(ModSet::SUPER));
        let is_named = NAMED.iter().any(|(named, _)| *named == event.key);
        let text = event.text.clone().filter(|_| !is_command && !is_named);
        // What it is without modifiers, so that Cmd+A is that of their layout.
        let plain = event.unshifted_codepoint.and_then(char::from_u32);
        let plain = plain.filter(|_| !is_named).and_then(on_keyboard);
        let code = match plain.or_else(|| place(event.key)) {
            Some(code) => code,
            // Whatever types something needs no place.
            None if text.is_some() => 0,
            None => return acts,
        };
        self.held.insert(event.key, code);
        acts.push(key(code, true, event.mods, text));
        acts
    }

    /// These modifiers are held, for what the pointer does.
    pub(crate) const fn holds(mods: ModSet) -> Act {
        Act::Holds(mods)
    }

    /// Cmd and this letter, down and up.
    pub(crate) fn chord(letter: char) -> Vec<Act> {
        let codes = on_keyboard(letter).into_iter();
        let acts = |code| [true, false].map(|down| key(code, down, ModSet::SUPER, None));
        codes.flat_map(acts).collect()
    }

    pub(crate) fn is_held(&self) -> bool {
        !self.held.is_empty()
    }

    /// Let go of all that is held.
    pub(crate) fn rest(&mut self) -> Vec<Act> {
        let held = std::mem::take(&mut self.held).into_values();
        let up = held.map(|code| key(code, false, ModSet::empty(), None));
        up.chain([Act::Holds(ModSet::empty())]).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::on_keyboard;

    #[test]
    fn keys_are_counted_as_carbon_counts_them() {
        let known = [
            ('a', 0),
            ('v', 9),
            ('b', 11),
            ('1', 18),
            ('5', 23),
            ('0', 29),
            ('p', 35),
            ('l', 37),
            ('.', 47),
            (' ', 49),
            ('`', 50),
        ];
        for (c, code) in known {
            assert_eq!(on_keyboard(c), Some(code), "{c}");
        }
    }
}
