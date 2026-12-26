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

/// The most bytes of one suggested answer.
pub const MAX_SUGGESTION_BYTES: usize = 512;

/// The most suggested answers of one question.
pub const MAX_SUGGESTIONS: usize = 16;

/// Whether `ch` shows as a gap, or as nothing at all.
const fn is_blank(ch: char) -> bool {
    ch.is_whitespace()
        || ch.is_control()
        || matches!(
            ch,
            '\u{200b}'
                | '\u{2800}'
                | '\u{115f}'
                | '\u{1160}'
                | '\u{3164}'
                | '\u{ffa0}'
                | '\u{feff}'
        )
}

/// A suggested answer on one line, as it is both shown and sent: no control
/// or bidi characters, and one space for each run of blanks.
#[must_use]
pub fn plain_answer(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let words = text
        .split(is_blank)
        .map(|word| word.replace(is_bidi_control, ""))
        .filter(|word| !word.is_empty());
    for word in words {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&word);
    }
    out
}

/// The answers a question may offer: each a [`plain_answer`], without those
/// that are empty or too long, and at most [`MAX_SUGGESTIONS`].
pub fn plain_answers<T: AsRef<str>>(answers: impl IntoIterator<Item = T>) -> Vec<String> {
    answers
        .into_iter()
        .map(|answer| plain_answer(answer.as_ref()))
        .filter(|answer| !answer.is_empty() && answer.len() <= MAX_SUGGESTION_BYTES)
        .take(MAX_SUGGESTIONS)
        .collect()
}

/// `value` quoted for human text: `'value'`.
///
/// These are the single quotes the argument parser also uses; commands to
/// run take backticks instead. Control and bidi characters are escaped, so
/// a value cannot rewrite the line around it.
#[must_use]
pub fn quoted(value: impl fmt::Display) -> String {
    format!("'{}'", escaped(&value.to_string(), is_unseen))
}

/// A whole message with its control and bidi characters escaped, so that no
/// name or link in it can write to the terminal. Its own lines and tabs stay.
#[must_use]
pub fn plain_message(text: &str) -> String {
    escaped(text, |ch| is_unseen(ch) && !matches!(ch, '\n' | '\t'))
}

/// Whether `ch` is a control or bidi character, which no name in a link has.
#[must_use]
pub const fn is_unseen(ch: char) -> bool {
    ch.is_control() || is_bidi_control(ch)
}

fn escaped(text: &str, escape: impl Fn(char) -> bool) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if escape(ch) {
            out.extend(ch.escape_default());
        } else {
            out.push(ch);
        }
    }
    out
}

/// `value`, a part of a link, with `%41` read as `A`. `None` for a malformed
/// escape or bytes that are not UTF-8.
#[must_use]
pub fn percent_decode(value: &str) -> Option<String> {
    let mut rest = value.bytes();
    let mut out = Vec::with_capacity(value.len());
    while let Some(byte) = rest.next() {
        out.push(if byte == b'%' {
            let mut digit = || char::from(rest.next()?).to_digit(16);
            u8::try_from(digit()? * 16 + digit()?).ok()?
        } else {
            byte
        });
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::{percent_decode, plain_answers, plain_message, quoted};

    #[test]
    fn percent_escapes_decode_or_refuse() {
        assert_eq!(percent_decode("a%20b%C3%a9").as_deref(), Some("a b\u{e9}"));
        for bad in ["%", "%4", "%+1", "%zz", "%ff"] {
            assert_eq!(percent_decode(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_message_keeps_its_lines_and_no_other_control_character() {
        assert_eq!(
            plain_message("no 'a\u{1b}]0;x\u{7}\rb\u{202e}'\n\tnext"),
            "no 'a\\u{1b}]0;x\\u{7}\\rb\\u{202e}'\n\tnext"
        );
    }

    #[test]
    fn quotes_once_and_escapes_controls_and_bidi() {
        assert_eq!(quoted("work"), "'work'");
        assert_eq!(quoted("a\nb"), "'a\\nb'");
        assert_eq!(quoted("x\u{202e}y"), "'x\\u{202e}y'");
        assert_eq!(quoted(7), "'7'");
    }

    #[test]
    fn a_suggested_answer_is_one_plain_line() {
        assert_eq!(
            plain_answers([
                " Yes \u{a0}\u{2800}\n and\u{202e} more ",
                "\t\u{200b}",
                "No"
            ]),
            ["Yes and more", "No"]
        );
        assert!(plain_answers(["x".repeat(513)]).is_empty());
        assert_eq!(plain_answers(["x"; 20]).len(), 16);
    }
}
