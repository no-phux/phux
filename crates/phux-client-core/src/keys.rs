//! Which key types a character, on a US keyboard.

use phux_protocol::input::key::PhysicalKey;

/// Physical key for a layout-resolved character, US-layout best effort.
///
/// Letters and digits by arithmetic, punctuation by name. Shifted symbols
/// map to their base key; the produced character travels in `text`, so the
/// server never re-derives it from key plus mods. Unknown characters fall
/// back to `Unidentified`; the server still receives them via `text`.
#[must_use]
pub fn physical_key_for_char(ch: char) -> PhysicalKey {
    use PhysicalKey as K;
    match ch {
        'a'..='z' => letter_key(ch as u32 - 'a' as u32),
        'A'..='Z' => letter_key(ch as u32 - 'A' as u32),
        '0'..='9' => digit_key(ch as u32 - '0' as u32),
        ' ' => K::Space,
        '-' | '_' => K::Minus,
        '=' | '+' => K::Equal,
        '[' | '{' => K::BracketLeft,
        ']' | '}' => K::BracketRight,
        '\\' | '|' => K::Backslash,
        ';' | ':' => K::Semicolon,
        '\'' | '"' => K::Quote,
        ',' | '<' => K::Comma,
        '.' | '>' => K::Period,
        '/' | '?' => K::Slash,
        '`' | '~' => K::Backquote,
        '!' => K::Digit1,
        '@' => K::Digit2,
        '#' => K::Digit3,
        '$' => K::Digit4,
        '%' => K::Digit5,
        '^' => K::Digit6,
        '&' => K::Digit7,
        '*' => K::Digit8,
        '(' => K::Digit9,
        ')' => K::Digit0,
        _ => K::Unidentified,
    }
}

/// `A = 20` .. `Z = 45` (phux-protocol discriminants).
fn letter_key(offset: u32) -> PhysicalKey {
    PhysicalKey::try_from(20 + offset).unwrap_or(PhysicalKey::Unidentified)
}

/// `Digit0 = 6` .. `Digit9 = 15`.
fn digit_key(offset: u32) -> PhysicalKey {
    PhysicalKey::try_from(6 + offset).unwrap_or(PhysicalKey::Unidentified)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shifted_symbol_is_the_key_below_it() {
        assert_eq!(physical_key_for_char('!'), PhysicalKey::Digit1);
        assert_eq!(physical_key_for_char('9'), PhysicalKey::Digit9);
        assert_eq!(physical_key_for_char('\u{6f22}'), PhysicalKey::Unidentified);
    }
}
