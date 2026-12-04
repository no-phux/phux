//! Rex key strings: `cmd+shift+d`, sequences `ctrl+b>c`, and modes `resize/h`.
//!
//! Modifiers and case don't matter, so a key is kept in one canonical form:
//! modifiers in the order `ctrl`, `alt`, `shift`, `cmd`, then the key.

use std::fmt;

/// A key that can't be parsed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown key {0:?}")]
pub struct KeyError(pub String);

/// One key with its modifiers.
#[allow(clippy::struct_excessive_bools)] // One flag per modifier key, as Rex spells chords.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Chord {
    /// Control.
    pub ctrl: bool,
    /// Option or Alt.
    pub alt: bool,
    /// Shift.
    pub shift: bool,
    /// Command, Super, Meta or Windows.
    pub cmd: bool,
    /// The key: a lowercase character, or a name such as `enter` or `f5`.
    pub key: String,
}

/// A key as `rex.bind` takes it: an optional mode, then one or more chords.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KeySpec {
    /// The mode the binding belongs to.
    pub mode: Option<String>,
    /// The chords, pressed one after another.
    pub chords: Vec<Chord>,
}

const NAMED: &[&str] = &[
    "enter",
    "escape",
    "tab",
    "space",
    "backspace",
    "delete",
    "left",
    "right",
    "up",
    "down",
    "home",
    "end",
    "pageup",
    "pagedown",
    "insert",
];

const ALIASES: &[(&str, &str)] = &[
    ("return", "enter"),
    ("esc", "escape"),
    ("del", "delete"),
    ("arrowleft", "left"),
    ("arrowright", "right"),
    ("arrowup", "up"),
    ("arrowdown", "down"),
    ("page_up", "pageup"),
    ("page_down", "pagedown"),
];

/// Physical key names, written `[Code]`, with the key each is on a US layout.
const CODES: &[(&str, &str)] = &[
    ("Minus", "-"),
    ("Equal", "="),
    ("BracketLeft", "["),
    ("BracketRight", "]"),
    ("Backslash", "\\"),
    ("Semicolon", ";"),
    ("Quote", "'"),
    ("Backquote", "`"),
    ("Comma", ","),
    ("Period", "."),
    ("Slash", "/"),
    ("Space", "space"),
    ("Enter", "enter"),
    ("Tab", "tab"),
    ("Escape", "escape"),
    ("Backspace", "backspace"),
    ("Delete", "delete"),
    ("ArrowLeft", "left"),
    ("ArrowRight", "right"),
    ("ArrowUp", "up"),
    ("ArrowDown", "down"),
    ("Home", "home"),
    ("End", "end"),
    ("PageUp", "pageup"),
    ("PageDown", "pagedown"),
    ("Insert", "insert"),
];

impl Chord {
    /// Parses one chord, such as `Cmd+Shift+D`.
    ///
    /// # Errors
    ///
    /// When a modifier or the key is unknown.
    pub fn parse(text: &str) -> Result<Self, KeyError> {
        let bad = || KeyError(text.to_owned());
        // `+` itself is the key in `cmd++`; Rex asks for `cmd+shift+=`, but
        // a trailing `+` must not read as an empty key.
        let (mods, key) = text.strip_suffix("++").map_or_else(
            || text.rsplit_once('+').unwrap_or(("", text)),
            |head| (head, "+"),
        );
        let mut chord = Self {
            ctrl: false,
            alt: false,
            shift: false,
            cmd: false,
            key: key_name(key).ok_or_else(bad)?,
        };
        for word in mods.split('+').filter(|w| !w.is_empty()) {
            match word.to_ascii_lowercase().as_str() {
                "cmd" | "command" | "super" | "meta" | "win" => chord.cmd = true,
                "ctrl" | "control" => chord.ctrl = true,
                "alt" | "opt" | "option" => chord.alt = true,
                "shift" => chord.shift = true,
                _ => return Err(bad()),
            }
        }
        Ok(chord)
    }

    /// The chord in phux's `[keybindings]` syntax, such as `C-M-f`; `cmd` is
    /// phux's `D-` (Super).
    #[must_use]
    pub fn to_phux(&self) -> String {
        let mut out = String::new();
        if self.ctrl {
            out.push_str("C-");
        }
        if self.alt {
            out.push_str("M-");
        }
        if self.shift {
            out.push_str("S-");
        }
        if self.cmd {
            out.push_str("D-");
        }
        out.push_str(&phux_key(&self.key));
        out
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, word) in [
            (self.ctrl, "ctrl+"),
            (self.alt, "alt+"),
            (self.shift, "shift+"),
            (self.cmd, "cmd+"),
        ] {
            if on {
                f.write_str(word)?;
            }
        }
        f.write_str(&self.key)
    }
}

fn key_name(key: &str) -> Option<String> {
    if let Some(code) = key.strip_prefix('[').and_then(|k| k.strip_suffix(']')) {
        return code_key(code);
    }
    let mut chars = key.chars();
    if let (Some(ch), None) = (chars.next(), chars.next()) {
        return (!ch.is_whitespace() && !ch.is_control()).then(|| ch.to_lowercase().collect());
    }
    let lower = key.to_ascii_lowercase();
    if let Some((_, name)) = ALIASES.iter().find(|(alias, _)| *alias == lower) {
        return Some((*name).to_owned());
    }
    if NAMED.contains(&lower.as_str()) {
        return Some(lower);
    }
    let n = lower.strip_prefix('f')?.parse::<u8>().ok()?;
    (1..=24).contains(&n).then_some(lower)
}

fn code_key(code: &str) -> Option<String> {
    if let Some(letter) = code.strip_prefix("Key").filter(|l| l.len() == 1) {
        return Some(letter.to_ascii_lowercase());
    }
    if let Some(digit) = code
        .strip_prefix("Digit")
        .or_else(|| code.strip_prefix("Numpad"))
        .filter(|d| d.len() == 1 && d.chars().all(|c| c.is_ascii_digit()))
    {
        return Some(digit.to_owned());
    }
    if let Some(n) = code.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()) {
        return (1..=24).contains(&n).then(|| format!("f{n}"));
    }
    CODES
        .iter()
        .find(|(name, _)| *name == code)
        .map(|(_, key)| (*key).to_owned())
}

/// The bytes a terminal sends for `chord` in its legacy encoding.
///
/// Every program reads that encoding: `ctrl+h` is `0x08`, `alt+x` is
/// `ESC x`, `up` is `ESC [ A`. `None` for a chord that encoding can't carry, such as one
/// with `cmd` or `ctrl` on a key that isn't a letter or `[\]^_ @`.
#[must_use]
pub fn encode(chord: &Chord) -> Option<String> {
    if chord.cmd {
        return None;
    }
    let base = match chord.key.as_str() {
        "enter" => "\r".to_owned(),
        "escape" => "\x1b".to_owned(),
        "tab" if chord.shift => "\x1b[Z".to_owned(),
        "tab" => "\t".to_owned(),
        "space" if chord.ctrl => "\0".to_owned(),
        "space" => " ".to_owned(),
        "backspace" => "\x7f".to_owned(),
        "delete" => "\x1b[3~".to_owned(),
        "up" => "\x1b[A".to_owned(),
        "down" => "\x1b[B".to_owned(),
        "right" => "\x1b[C".to_owned(),
        "left" => "\x1b[D".to_owned(),
        "home" => "\x1b[H".to_owned(),
        "end" => "\x1b[F".to_owned(),
        "pageup" => "\x1b[5~".to_owned(),
        "pagedown" => "\x1b[6~".to_owned(),
        key => {
            let mut chars = key.chars();
            let (Some(ch), None) = (chars.next(), chars.next()) else {
                return None;
            };
            if chord.ctrl {
                let upper = ch.to_ascii_uppercase();
                if !matches!(upper, '@'..='_') {
                    return None;
                }
                char::from(upper as u8 & 0x1f).to_string()
            } else if chord.shift {
                ch.to_uppercase().collect()
            } else {
                ch.to_string()
            }
        }
    };
    Some(if chord.alt {
        format!("\x1b{base}")
    } else {
        base
    })
}

fn phux_key(key: &str) -> String {
    let named = match key {
        "enter" => "Enter",
        "escape" => "Esc",
        "tab" => "Tab",
        "space" => "Space",
        "backspace" => "Backspace",
        "delete" => "Delete",
        "left" => "Left",
        "right" => "Right",
        "up" => "Up",
        "down" => "Down",
        "home" => "Home",
        "end" => "End",
        "pageup" => "PageUp",
        "pagedown" => "PageDown",
        "insert" => "Insert",
        other => {
            return other
                .strip_prefix('f')
                .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
                .map_or_else(|| other.to_owned(), |n| format!("F{n}"));
        }
    };
    named.to_owned()
}

impl KeySpec {
    /// Parses `[mode/]chord[>chord...]`.
    ///
    /// # Errors
    ///
    /// When the mode is empty or a chord can't be parsed.
    pub fn parse(text: &str) -> Result<Self, KeyError> {
        let bad = || KeyError(text.to_owned());
        let (mode, keys) = match text.split_once('/') {
            // `ctrl+/` is a key, not a mode.
            Some((mode, keys)) if !keys.is_empty() && !mode.ends_with('+') => {
                if mode.is_empty()
                    || !mode
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                {
                    return Err(bad());
                }
                (Some(mode.to_owned()), keys)
            }
            _ => (None, text),
        };
        let chords = split_sequence(keys)
            .into_iter()
            .map(Chord::parse)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| bad())?;
        if chords.is_empty() {
            return Err(bad());
        }
        Ok(Self { mode, chords })
    }

    /// The chords as Rex writes a key, without the mode: `ctrl+b>c`.
    #[must_use]
    pub fn key(&self) -> String {
        self.chords
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(">")
    }

    /// The sequence in phux's syntax, such as `C-b c`.
    #[must_use]
    pub fn to_phux(&self) -> String {
        let chords: Vec<String> = self.chords.iter().map(Chord::to_phux).collect();
        chords.join(" ")
    }
}

impl fmt::Display for KeySpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(mode) = &self.mode {
            write!(f, "{mode}/")?;
        }
        f.write_str(&self.key())
    }
}

/// Splits a sequence at `>`, keeping a `>` that is itself a key.
fn split_sequence(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let is_key = i == start || bytes.get(i.wrapping_sub(1)) == Some(&b'+');
        if bytes[i] == b'>' && !is_key {
            out.push(&text[start..i]);
            start = i + 1;
        }
        i += 1;
    }
    out.push(&text[start..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_are_canonical() {
        let a = KeySpec::parse("Cmd+Shift+D").ok();
        let b = KeySpec::parse("shift+cmd+d").ok();
        assert_eq!(a, b);
        assert_eq!(b.map(|k| k.key()).as_deref(), Some("shift+cmd+d"));
    }

    #[test]
    fn sequences_and_modes() {
        let k = KeySpec::parse("resize/ctrl+b>c").ok();
        assert_eq!(k.as_ref().and_then(|k| k.mode.as_deref()), Some("resize"));
        assert_eq!(k.as_ref().map(KeySpec::key).as_deref(), Some("ctrl+b>c"));
        assert_eq!(k.map(|k| k.to_phux()).as_deref(), Some("C-b c"));
        assert_eq!(
            KeySpec::parse("ctrl+/").ok().map(|k| k.key()).as_deref(),
            Some("ctrl+/")
        );
        assert_eq!(
            KeySpec::parse("shift+>").ok().map(|k| k.key()).as_deref(),
            Some("shift+>")
        );
    }

    #[test]
    fn phux_translation() {
        let k = |s: &str| KeySpec::parse(s).ok().map(|k| k.to_phux());
        assert_eq!(k("ctrl+alt+left").as_deref(), Some("C-M-Left"));
        assert_eq!(k("alt+[KeyH]").as_deref(), Some("M-h"));
        assert_eq!(k("f5").as_deref(), Some("F5"));
        assert_eq!(k("cmd+d").as_deref(), Some("D-d"));
        assert_eq!(k("ctrl+alt+cmd+l").as_deref(), Some("C-M-D-l"));
    }

    #[test]
    fn keys_encode_as_a_terminal_sends_them() {
        let e = |s: &str| {
            KeySpec::parse(s)
                .ok()
                .and_then(|k| k.chords.first().and_then(encode))
        };
        assert_eq!(e("ctrl+h").as_deref(), Some("\x08"));
        assert_eq!(e("ctrl+l").as_deref(), Some("\x0c"));
        assert_eq!(e("alt+l").as_deref(), Some("\x1bl"));
        assert_eq!(e("up").as_deref(), Some("\x1b[A"));
        assert_eq!(e("shift+a").as_deref(), Some("A"));
        assert_eq!(e("cmd+a"), None);
        assert_eq!(e("ctrl+f5"), None);
    }

    #[test]
    fn unknown_keys_fail() {
        assert!(KeySpec::parse("hyper+d").is_err());
        assert!(KeySpec::parse("ctrl+foo").is_err());
        assert!(KeySpec::parse("").is_err());
    }
}
