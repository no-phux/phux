//! Quoting a value inside human text. One style for every crate that
//! writes a message a person reads: the CLI, the server's refusals, the
//! MCP tools and config findings.

use std::fmt;

/// The explicit bidi formatting characters: the embedding/override set
/// (`U+202A`-`U+202E`), the isolates (`U+2066`-`U+2069`), and the
/// standalone marks (`U+061C`, `U+200E`, `U+200F`).
#[must_use]
pub const fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

/// `value` quoted for human text: `'value'`.
///
/// These are the single quotes the argument parser also uses; commands to
/// run take backticks instead. Control and bidi characters are escaped, so
/// a value cannot rewrite the line around it.
#[must_use]
pub fn quoted(value: impl fmt::Display) -> String {
    let mut out = String::from("'");
    for ch in value.to_string().chars() {
        if ch.is_control() || is_bidi_control(ch) {
            out.extend(ch.escape_default());
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

#[cfg(test)]
mod tests {
    use super::quoted;

    #[test]
    fn quotes_once_and_escapes_controls_and_bidi() {
        assert_eq!(quoted("work"), "'work'");
        assert_eq!(quoted("a\nb"), "'a\\nb'");
        assert_eq!(quoted("x\u{202e}y"), "'x\\u{202e}y'");
        assert_eq!(quoted(7), "'7'");
    }
}
