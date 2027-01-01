//! Keys by the names that scripts and web pages have for them.

use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};

/// The key a script named, such as `Enter`, `a` or `Control+Shift+Tab`, down
/// and up.
///
/// # Errors
///
/// There is no such key.
pub fn named(name: &str) -> Result<[KeyEvent; 2], String> {
    let unknown = || format!("there is no key {name:?}");
    // A plus is a key too.
    let split = name.char_indices().rev().skip(1).find(|(_, c)| *c == '+');
    let (held, last) = split.map_or(("", name), |(at, _)| (&name[..at], &name[at + 1..]));
    let mut mods = ModSet::empty();
    for held in held.split('+').filter(|held| !held.is_empty()) {
        mods |= match held.to_ascii_lowercase().as_str() {
            "shift" => ModSet::SHIFT,
            "control" | "ctrl" => ModSet::CTRL,
            "alt" | "option" => ModSet::ALT,
            "meta" | "super" | "cmd" | "command" => ModSet::SUPER,
            _ => return Err(unknown()),
        };
    }
    let mut chars = last.chars();
    let only = chars.next().filter(|_| chars.as_str().is_empty());
    let key = only.map_or_else(
        || every_key().find(|key| code(*key).eq_ignore_ascii_case(last)),
        |only| every_key().find(|key| typed(*key) == Some(only.to_ascii_lowercase())),
    );
    let key = match (key, only) {
        (Some(key), _) => key,
        (None, Some(_)) => PhysicalKey::Unidentified,
        (None, None) => return Err(unknown()),
    };
    let event = |action| KeyEvent {
        action,
        key,
        mods,
        consumed_mods: ModSet::empty(),
        composing: false,
        text: only.map(String::from),
        unshifted_codepoint: None,
    };
    Ok([event(KeyAction::Press), event(KeyAction::Release)])
}

/// Every key there is a number for.
fn every_key() -> impl Iterator<Item = PhysicalKey> {
    (1..=u32::from(u8::MAX)).filter_map(|number| PhysicalKey::try_from(number).ok())
}

/// The key by its place on the keyboard, as W3C names it.
#[must_use]
pub fn code(key: PhysicalKey) -> String {
    let name = format!("{key:?}");
    if name.len() == 1 {
        format!("Key{name}")
    } else {
        name
    }
}

/// What a key types on an American keyboard, without Shift.
#[must_use]
pub fn typed(key: PhysicalKey) -> Option<char> {
    let name = format!("{key:?}");
    let digit = name
        .strip_prefix("Digit")
        .or_else(|| name.strip_prefix("Numpad"));
    if let Some(digit) = digit.filter(|digit| digit.len() == 1) {
        return digit.chars().next();
    }
    if name.len() == 1 {
        return name.to_ascii_lowercase().chars().next();
    }
    Some(match key {
        PhysicalKey::Space => ' ',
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
        _ => return None,
    })
}
