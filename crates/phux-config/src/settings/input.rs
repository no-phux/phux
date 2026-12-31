//! The text a person writes for a setting, read by the setting's kind.
//!
//! The settings page's value editor and `phux config set` both read it here.

use super::{Edit, SettingKind};
use crate::theme_slots::is_color;

/// Read `text` as an edit for `kind`: the inverse of
/// [`render_value`](super::render_value).
///
/// # Errors
///
/// What the text would have to be, when it is not a value of `kind`.
pub fn parse_input(kind: SettingKind, text: &str) -> Result<Edit, String> {
    if kind.accepts_unset() && is_unset_word(text) {
        return Ok(Edit::Unset);
    }
    match kind {
        SettingKind::Bool => parse_bool_edit(text, "expected true or false"),
        SettingKind::OptionalBool => parse_bool_edit(text, "expected true, false, or unset"),
        SettingKind::Integer { min, max } | SettingKind::OptionalInteger { min, max } => {
            parse_int(text, min, max)
        }
        SettingKind::Text | SettingKind::Chord => {
            require_non_empty(text)?;
            Ok(set_string(text))
        }
        SettingKind::OptionalText => Ok(set_string(text)),
        SettingKind::OptionalSound => Ok(parse_bool(text).map_or_else(
            || set_string(text),
            |on| Edit::Set(toml::Value::Boolean(on)),
        )),
        SettingKind::OptionalNumber { min, max } => parse_number(text, min, max),
        SettingKind::Choice(variants) | SettingKind::OptionalChoice(variants) => {
            parse_choice(text, variants)
        }
        SettingKind::Argv => {
            let words = split_words(text)?;
            Ok(Edit::Set(toml::Value::Array(
                words.into_iter().map(toml::Value::String).collect(),
            )))
        }
        SettingKind::Color => {
            require_non_empty(text)?;
            if !is_color(text) {
                return Err("not a color: use a name, #rrggbb, or an index 0-255".to_owned());
            }
            Ok(set_string(text))
        }
    }
}

const fn is_unset_word(text: &str) -> bool {
    text.is_empty() || text.eq_ignore_ascii_case("unset")
}

fn require_non_empty(text: &str) -> Result<(), String> {
    if text.is_empty() {
        return Err("cannot be empty; use Del to fall back to the shipped default".to_owned());
    }
    Ok(())
}

fn set_string(text: &str) -> Edit {
    Edit::Set(toml::Value::String(text.to_owned()))
}

fn parse_bool_edit(text: &str, expected: &str) -> Result<Edit, String> {
    parse_bool(text)
        .map(|b| Edit::Set(toml::Value::Boolean(b)))
        .ok_or_else(|| expected.to_owned())
}

/// Match `text` case-insensitively against the choice's variants.
fn parse_choice(text: &str, variants: &[&str]) -> Result<Edit, String> {
    let lowered = text.to_lowercase();
    variants
        .iter()
        .find(|v| **v == lowered)
        .map(|v| set_string(v))
        .ok_or_else(|| format!("expected one of {}", variants.join(", ")))
}

fn parse_bool(text: &str) -> Option<bool> {
    match text.to_ascii_lowercase().as_str() {
        "true" | "on" | "yes" | "1" => Some(true),
        "false" | "off" | "no" | "0" => Some(false),
        _ => None,
    }
}

fn parse_int(text: &str, min: i64, max: i64) -> Result<Edit, String> {
    let value: i64 = text
        .replace('_', "")
        .parse()
        .map_err(|_| format!("expected an integer between {min} and {max}"))?;
    if value < min || value > max {
        return Err(format!("must be between {min} and {max}"));
    }
    Ok(Edit::Set(toml::Value::Integer(value)))
}

/// A whole number is written as one: `14`, not `14.0`.
fn parse_number(text: &str, min: u8, max: u8) -> Result<Edit, String> {
    if text.parse::<i64>().is_ok() {
        return parse_int(text, min.into(), max.into());
    }
    let value: f64 = text
        .parse()
        .map_err(|_| format!("expected a number between {min} and {max}"))?;
    if !(f64::from(min)..=f64::from(max)).contains(&value) {
        return Err(format!("must be between {min} and {max}"));
    }
    Ok(Edit::Set(toml::Value::Float(value)))
}

/// Split a command line into words the way a POSIX shell would for the
/// common cases: whitespace separates, single quotes are literal, double
/// quotes allow `\"` and `\\`, a backslash escapes the next character.
fn split_words(text: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_word = false;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c.is_whitespace() {
            if in_word {
                words.push(std::mem::take(&mut current));
                in_word = false;
            }
            continue;
        }
        in_word = true;
        match c {
            '\'' => read_single_quoted(&mut chars, &mut current)?,
            '"' => read_double_quoted(&mut chars, &mut current)?,
            '\\' => current.push(chars.next().ok_or("trailing backslash")?),
            c => current.push(c),
        }
    }
    if in_word {
        words.push(current);
    }
    Ok(words)
}

/// Consume a single-quoted span through its closing quote: every character
/// is literal.
fn read_single_quoted(chars: &mut std::str::Chars<'_>, out: &mut String) -> Result<(), String> {
    loop {
        match chars.next() {
            Some('\'') => return Ok(()),
            Some(ch) => out.push(ch),
            None => return Err("unterminated single quote".to_owned()),
        }
    }
}

/// Consume a double-quoted span through its closing quote: a backslash
/// escapes `"`, `\`, `$`, and `` ` `` and is kept literally before anything
/// else.
fn read_double_quoted(chars: &mut std::str::Chars<'_>, out: &mut String) -> Result<(), String> {
    const UNTERMINATED: &str = "unterminated double quote";
    loop {
        match chars.next().ok_or(UNTERMINATED)? {
            '"' => return Ok(()),
            '\\' => match chars.next().ok_or(UNTERMINATED)? {
                esc @ ('"' | '\\' | '$' | '`') => out.push(esc),
                other => {
                    out.push('\\');
                    out.push(other);
                }
            },
            ch => out.push(ch),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<String> {
        split_words(text).unwrap_or_else(|err| panic!("{text}: {err}"))
    }

    #[test]
    fn split_words_handles_quotes_and_escapes() {
        assert_eq!(
            words("curl -sf 'a b' \"c \\\" d\" e\\ f"),
            vec!["curl", "-sf", "a b", "c \" d", "e f"]
        );
        assert_eq!(words("   "), Vec::<String>::new());
        assert!(split_words("'open").is_err());
        assert!(split_words("trailing\\").is_err());
        // An empty quoted span is still a word; quotes join adjacent text.
        assert_eq!(words("a '' b"), vec!["a", "", "b"]);
        assert_eq!(words("x'y z'\"w\""), vec!["xy zw"]);
        // Inside double quotes only `"`, `\`, `$`, and `` ` `` are escapes.
        assert_eq!(words(r#""\$ \` \n""#), vec![r"$ ` \n"]);
        assert_eq!(
            split_words("\"open").unwrap_err(),
            "unterminated double quote"
        );
        assert_eq!(
            split_words("\"open\\").unwrap_err(),
            "unterminated double quote"
        );
        assert_eq!(
            split_words("'open").unwrap_err(),
            "unterminated single quote"
        );
        assert_eq!(split_words("x\\").unwrap_err(), "trailing backslash");
    }

    #[test]
    fn parse_input_covers_every_kind() {
        assert_eq!(
            parse_input(SettingKind::Bool, "on"),
            Ok(Edit::Set(toml::Value::Boolean(true)))
        );
        assert!(parse_input(SettingKind::Bool, "maybe").is_err());
        assert_eq!(parse_input(SettingKind::OptionalBool, ""), Ok(Edit::Unset));
        assert_eq!(
            parse_input(SettingKind::Integer { min: 0, max: 10 }, "7"),
            Ok(Edit::Set(toml::Value::Integer(7)))
        );
        assert!(parse_input(SettingKind::Integer { min: 0, max: 10 }, "11").is_err());
        assert_eq!(
            parse_input(SettingKind::OptionalInteger { min: 1, max: 9 }, "unset"),
            Ok(Edit::Unset)
        );
        assert_eq!(
            parse_input(SettingKind::Choice(&["left", "right"]), "RIGHT"),
            Ok(Edit::Set(toml::Value::String("right".to_owned())))
        );
        assert!(parse_input(SettingKind::Choice(&["left", "right"]), "up").is_err());
        assert!(parse_input(SettingKind::Text, "").is_err());
        assert_eq!(parse_input(SettingKind::OptionalText, ""), Ok(Edit::Unset));
        assert!(parse_input(SettingKind::Color, "#12345").is_err());
        assert!(parse_input(SettingKind::Color, "cyan").is_ok());
        // Unset words apply only to the optional kinds and argv.
        assert_eq!(parse_input(SettingKind::Argv, "UNSET"), Ok(Edit::Unset));
        assert_eq!(
            parse_input(SettingKind::Argv, "a 'b c'"),
            Ok(Edit::Set(toml::Value::Array(vec![
                toml::Value::String("a".to_owned()),
                toml::Value::String("b c".to_owned()),
            ])))
        );
        assert_eq!(
            parse_input(SettingKind::Text, "unset"),
            Ok(Edit::Set(toml::Value::String("unset".to_owned())))
        );
        assert_eq!(
            parse_input(SettingKind::Bool, "").unwrap_err(),
            "expected true or false"
        );
        assert_eq!(
            parse_input(SettingKind::OptionalBool, "maybe").unwrap_err(),
            "expected true, false, or unset"
        );
        assert!(parse_input(SettingKind::Integer { min: 0, max: 9 }, "unset").is_err());
        assert!(parse_input(SettingKind::Chord, "").is_err());
        assert_eq!(
            parse_input(SettingKind::Color, "").unwrap_err(),
            "cannot be empty; use Del to fall back to the shipped default"
        );
        assert_eq!(
            parse_input(SettingKind::Choice(&["left", "right"]), "up").unwrap_err(),
            "expected one of left, right"
        );
    }

    #[test]
    fn a_sound_is_a_switch_a_name_or_a_file() {
        let read = |text| parse_input(SettingKind::OptionalSound, text);
        assert_eq!(read("on"), Ok(Edit::Set(true.into())));
        assert_eq!(read("false"), Ok(Edit::Set(false.into())));
        for text in ["Glass", "~/Sounds/my ding.wav"] {
            assert_eq!(read(text), Ok(Edit::Set(text.into())));
        }
        assert_eq!(read("unset"), Ok(Edit::Unset));
    }

    #[test]
    fn a_number_need_not_be_whole() {
        let number = SettingKind::OptionalNumber { min: 1, max: 2 };
        assert_eq!(
            parse_input(number, "1.3"),
            Ok(Edit::Set(toml::Value::Float(1.3)))
        );
        assert_eq!(
            parse_input(number, "2"),
            Ok(Edit::Set(toml::Value::Integer(2)))
        );
        assert_eq!(parse_input(number, "unset"), Ok(Edit::Unset));
        for bad in ["2.1", "0", "nan", "inf", "wide"] {
            assert!(parse_input(number, bad).is_err(), "{bad}");
        }
    }
}
