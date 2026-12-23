//! Key-spec arguments: the rule the parent module documents, and the
//! [`InputEvent`]s an argument list becomes.

use phux_config::keybind::{NAMED_KEYS, parse_chord};
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::PhysicalKey;
use phux_protocol::input::paste::{PasteEvent, PasteTrust};

use crate::attach::input::{StdinParser, make_named_key};

/// The bytes of a named key (case-insensitive), if `arg` is one.
fn named_key_bytes(arg: &str) -> Option<&'static [u8]> {
    Some(match arg.to_ascii_lowercase().as_str() {
        "enter" | "return" => b"\r",
        "tab" => b"\t",
        "escape" | "esc" => b"\x1b",
        "space" => b" ",
        "bspace" | "backspace" => b"\x7f",
        "up" => b"\x1b[A",
        "down" => b"\x1b[B",
        "right" => b"\x1b[C",
        "left" => b"\x1b[D",
        "home" => b"\x1b[H",
        "end" => b"\x1b[F",
        _ => return None,
    })
}

/// tmux spellings the `[keybindings]` grammar lacks, with its name for each.
const KEY_ALIASES: &[(&str, &str)] = &[
    ("Return", "Enter"),
    ("BSpace", "Backspace"),
    ("PPage", "PageUp"),
    ("PgUp", "PageUp"),
    ("NPage", "PageDown"),
    ("PgDn", "PageDown"),
    ("IC", "Insert"),
    ("DC", "Delete"),
    ("BTab", "BackTab"),
];

/// Every key name an argument may spell, with its `[keybindings]` name.
fn key_names() -> impl Iterator<Item = (&'static str, &'static str)> {
    NAMED_KEYS
        .iter()
        .map(|(name, _)| (*name, *name))
        .chain(KEY_ALIASES.iter().copied())
}

/// The `[keybindings]` spelling of key name `name`, matched ignoring case.
fn key_name(name: &str) -> Option<String> {
    if let Some(n) = function_key_number(name) {
        return (1..=24).contains(&n).then(|| format!("F{n}"));
    }
    key_names()
        .find(|(alias, _)| alias.eq_ignore_ascii_case(name))
        .map(|(_, canonical)| canonical.to_owned())
}

/// `n` for `Fn`/`fn` with `n` all digits.
fn function_key_number(name: &str) -> Option<u32> {
    let digits = name.strip_prefix(['F', 'f'])?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(digits.parse().unwrap_or(u32::MAX))
}

/// What one key-spec argument means.
enum Spec {
    /// Literal text.
    Text,
    /// What a terminal sends for it, read through the [`StdinParser`].
    Bytes(Vec<u8>),
    /// A key the `[keybindings]` grammar names, built directly.
    Key(InputEvent),
}

/// Read one argument, or say why it looks like a key but is none.
fn parse_spec(arg: &str) -> Result<Spec, String> {
    if arg.is_empty() {
        return Err("an empty argument types nothing".to_owned());
    }
    let (mods, key) = split_modifiers(arg);
    if mods.is_empty() {
        if let Some(bytes) = named_key_bytes(arg) {
            return Ok(Spec::Bytes(bytes.to_vec()));
        }
        if let Some(name) = key_name(arg) {
            return chord(&name);
        }
        return mistyped_key(arg).map_or(Ok(Spec::Text), Err);
    }
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (None, _) => Err(format!("`{arg}` names no key after its modifier")),
        (Some(c), None) if c.is_ascii() => modified_char(c, &mods).map(Spec::Bytes),
        (Some(_), None) => Err("a modifier takes one ASCII character or a key name".to_owned()),
        _ => key_name(key).map_or_else(
            || Err(mistyped_key(key).unwrap_or_else(|| format!("`{key}` is not a key name"))),
            |name| chord(&format!("{mods}{name}")),
        ),
    }
}

/// Split leading `C-`/`M-`/`S-` (any case) off `arg`: the modifiers in
/// `[keybindings]` spelling (`C-M-`) and the rest.
fn split_modifiers(arg: &str) -> (String, &str) {
    let mut mods = String::new();
    let mut rest = arg;
    while let [m @ (b'c' | b'C' | b'm' | b'M' | b's' | b'S'), b'-', ..] = rest.as_bytes() {
        mods.push(char::from(m.to_ascii_uppercase()));
        mods.push('-');
        rest = &rest[2..];
    }
    (mods, rest)
}

/// The bytes for one ASCII character under `mods`: Shift upper-cases, Ctrl
/// makes a control byte, Meta prefixes ESC.
fn modified_char(c: char, mods: &str) -> Result<Vec<u8>, String> {
    let mut byte = c as u8;
    if mods.contains('S') {
        byte = byte.to_ascii_uppercase();
    }
    if mods.contains('C') {
        byte = ctrl_byte(byte).ok_or_else(|| format!("Ctrl has no control byte for `{c}`"))?;
    }
    Ok(if mods.contains('M') {
        vec![0x1b, byte]
    } else {
        vec![byte]
    })
}

/// The control byte a terminal sends for Ctrl plus `byte`: `@`, letters and
/// `[ \ ] ^ _` drop to C0, `/` is `_` and `?` is DEL. Digits follow xterm:
/// `2` is NUL, `3`-`7` are ESC to US and `8` is DEL.
const fn ctrl_byte(byte: u8) -> Option<u8> {
    match byte.to_ascii_uppercase() {
        b @ b'@'..=b'_' => Some(b & 0x1f),
        b'/' => Some(0x1f),
        b'?' | b'8' => Some(0x7f),
        b'2' => Some(0x00),
        b @ b'3'..=b'7' => Some(b - b'3' + 0x1b),
        _ => None,
    }
}

/// The key event for a `[keybindings]` chord such as `C-Space` or `F5`.
fn chord(spec: &str) -> Result<Spec, String> {
    let chord = parse_chord(spec).map_err(|err| err.to_string())?;
    let mut event = make_named_key(chord.key, chord.modifiers);
    if chord.key == PhysicalKey::Space {
        // The encoder derives a control byte from the codepoint, not the key.
        event.unshifted_codepoint = Some(u32::from(b' '));
    }
    Ok(Spec::Key(InputEvent::Key(event)))
}

/// Why a plain argument written like a key name is none, if it is.
fn mistyped_key(arg: &str) -> Option<String> {
    if arg.starts_with('F') && function_key_number(arg).is_some() {
        return Some("function keys run from F1 to F24".to_owned());
    }
    let first = arg.chars().next()?;
    if !first.is_ascii_uppercase() || arg.contains(char::is_whitespace) {
        return None;
    }
    let lower = arg.to_ascii_lowercase();
    key_names()
        .map(|(alias, _)| alias)
        .filter(|name| name.len() >= 4 && name.starts_with(first))
        .find(|name| phux_config::vocab::levenshtein(&lower, &name.to_ascii_lowercase()) == 1)
        .map(|name| format!("one letter off `{name}`"))
}

/// An argument [`check_keys`] refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeySpecError {
    /// Zero-based position of the argument.
    pub index: usize,
    /// The argument as typed.
    pub spec: String,
    /// Why it is not a key.
    pub reason: String,
}

/// Refuse the first argument that looks like a key name but is none
/// (module docs), before anything is sent.
///
/// # Errors
///
/// The first refused argument.
pub fn check_keys(args: &[String]) -> Result<(), KeySpecError> {
    for (index, arg) in args.iter().enumerate() {
        parse_spec(arg).map_err(|reason| KeySpecError {
            index,
            spec: arg.clone(),
            reason,
        })?;
    }
    Ok(())
}

/// Translate all key-spec args into [`InputEvent`]s.
///
/// A literal run followed by `Enter` becomes one trusted paste plus the key,
/// so the server can bracket it when the pane has DEC mode 2004 on. An
/// argument [`check_keys`] would refuse is typed as text.
#[must_use]
pub fn events_for(args: &[String]) -> Vec<InputEvent> {
    let spec = |arg: &str| parse_spec(arg).unwrap_or(Spec::Text);
    let mut parser = StdinParser::default();
    let mut events = Vec::new();
    let mut index = 0;

    while index < args.len() {
        match spec(&args[index]) {
            Spec::Bytes(bytes) => {
                parser.feed_into(&bytes, &mut events);
                index += 1;
                continue;
            }
            Spec::Key(event) => {
                parser.flush_into(&mut events);
                events.push(event);
                index += 1;
                continue;
            }
            Spec::Text => {}
        }

        let literal_start = index;
        while index < args.len() && matches!(spec(&args[index]), Spec::Text) {
            index += 1;
        }
        if index < args.len() && is_enter_spec(&args[index]) {
            events.extend(parser.flush());
            let data = args[literal_start..index]
                .iter()
                .flat_map(|arg| arg.bytes())
                .collect();
            events.push(InputEvent::Paste(PasteEvent {
                trust: PasteTrust::Trusted,
                data,
            }));
        } else {
            for arg in &args[literal_start..index] {
                events.extend(parser.feed(arg.as_bytes()));
            }
        }
    }
    events.extend(parser.flush());
    events
}

fn is_enter_spec(arg: &str) -> bool {
    matches!(arg.to_ascii_lowercase().as_str(), "enter" | "return")
}

#[cfg(test)]
mod props;

#[cfg(test)]
mod tests {
    use super::*;

    fn args(specs: &[&str]) -> Vec<String> {
        specs.iter().map(|spec| (*spec).to_owned()).collect()
    }

    /// The events one argument alone becomes.
    fn one(spec: &str) -> Vec<InputEvent> {
        events_for(&args(&[spec]))
    }

    #[test]
    fn key_specs_map_to_terminal_bytes() {
        for (spec, bytes) in [
            ("Enter", &b"\r"[..]),
            ("tab", b"\t"),
            ("Escape", b"\x1b"),
            ("Up", b"\x1b[A"),
            ("C-c", b"\x03"),
            ("c-a", b"\x01"),
            ("M-x", b"\x1bx"),
            ("C-M-a", b"\x1b\x01"),
            ("C-\\", b"\x1c"),
            ("C-/", b"\x1f"),
            ("C-?", b"\x7f"),
            ("C-2", b"\x00"),
            ("C-3", b"\x1b"),
            ("C-7", b"\x1f"),
            ("C-8", b"\x7f"),
        ] {
            let mut parser = StdinParser::default();
            let mut expected = parser.feed(bytes);
            expected.extend(parser.flush());
            assert_eq!(one(spec), expected, "{spec}");
        }
    }

    /// Every `[keybindings]` key name and every tmux name is a key, spelled
    /// in any case, alone or under a modifier; none is typed as text.
    #[test]
    fn every_keybinding_and_tmux_key_name_is_a_key() {
        let mut names: Vec<String> = key_names().map(|(alias, _)| alias.to_owned()).collect();
        names.extend((1..=24).map(|n| format!("F{n}")));
        for name in names {
            for spec in [
                name.clone(),
                name.to_ascii_lowercase(),
                name.to_ascii_uppercase(),
                format!("C-{name}"),
                format!("s-M-{name}"),
            ] {
                assert_eq!(check_keys(&args(&[&spec])), Ok(()), "{spec}");
                let events = one(&spec);
                assert!(
                    !events.is_empty()
                        && events.iter().all(|event| matches!(
                            event,
                            InputEvent::Key(key) if key.text.as_deref().is_none_or(|text| text == " ")
                        )),
                    "{spec} must be a key, not text: {events:?}"
                );
            }
        }
    }

    #[test]
    fn named_keys_carry_their_physical_key_and_modifiers() {
        use phux_protocol::input::key::ModSet;
        for (spec, key, mods) in [
            ("F1", PhysicalKey::F1, ModSet::empty()),
            ("PageUp", PhysicalKey::PageUp, ModSet::empty()),
            ("PPage", PhysicalKey::PageUp, ModSet::empty()),
            ("NPage", PhysicalKey::PageDown, ModSet::empty()),
            ("DC", PhysicalKey::Delete, ModSet::empty()),
            ("IC", PhysicalKey::Insert, ModSet::empty()),
            ("BTab", PhysicalKey::Tab, ModSet::SHIFT),
            ("C-Space", PhysicalKey::Space, ModSet::CTRL),
            ("M-Enter", PhysicalKey::Enter, ModSet::ALT),
        ] {
            match one(spec).as_slice() {
                [InputEvent::Key(event)] => {
                    assert_eq!((event.key, event.mods), (key, mods), "{spec}");
                }
                other => panic!("{spec}: {other:?}"),
            }
        }
    }

    /// The rule for "looks like a key name": a modifier without a key, an
    /// unknown name under a modifier, `F` past 24, and a capitalised word
    /// one edit from a key name are refused; ordinary words are text.
    #[test]
    fn lookalike_key_names_are_refused_and_words_are_text() {
        for spec in [
            "PageUpp",
            "Entr",
            "Escpe",
            "Delet",
            "BackTabb",
            "F25",
            "F0",
            "C-",
            "M-",
            "C-M-",
            "C-cc",
            "c-esc2",
            "M-hello",
            "S-PageUpp",
            "C-\u{e9}",
            "C-1",
            "C-9",
            "C-;",
            "",
        ] {
            let err = check_keys(&args(&["ok", spec])).expect_err(spec);
            assert_eq!((err.index, err.spec.as_str()), (1, spec));
        }
        assert!(
            check_keys(&args(&["PageUpp"]))
                .unwrap_err()
                .reason
                .contains("`PageUp`")
        );
        for word in [
            "and",
            "lift",
            "entr",
            "Tag",
            "Ends",
            "Night",
            "hello world",
            "x",
            "F",
            "Fx",
            "echo hi",
            "Hello",
        ] {
            assert_eq!(check_keys(&args(&[word])), Ok(()), "{word}");
            assert!(
                one(word)
                    .iter()
                    .all(|event| matches!(event, InputEvent::Key(key) if key.text.is_some())),
                "{word} must be typed as text"
            );
        }
    }

    /// What a legacy pane's program reads for each Ctrl punctuation and
    /// digit chord, through the server's key encoder.
    #[test]
    fn ctrl_punctuation_reaches_a_legacy_pane_as_its_control_byte() {
        let terminal = libghostty_vt::Terminal::new(80, 24).expect("terminal");
        let mut encoder = phux_terminal::input::PerTerminalKeyEncoder::new().expect("encoder");
        for (spec, byte) in [
            ("C-[", 0x1b),
            ("C-\\", 0x1c),
            ("C-]", 0x1d),
            ("C-^", 0x1e),
            ("C-_", 0x1f),
            ("C-/", 0x1f),
            ("C-@", 0x00),
            ("C-2", 0x00),
            ("C-3", 0x1b),
            ("C-4", 0x1c),
            ("C-5", 0x1d),
            ("C-6", 0x1e),
            ("C-7", 0x1f),
            ("C-8", 0x7f),
        ] {
            let bytes: Vec<u8> = one(spec)
                .iter()
                .flat_map(|event| match event {
                    InputEvent::Key(key) => {
                        encoder.encode(key, &terminal).expect("encode").to_vec()
                    }
                    other => panic!("{spec}: {other:?}"),
                })
                .collect();
            assert_eq!(bytes, [byte], "{spec}");
        }
    }

    #[test]
    fn literal_text_before_enter_becomes_submission_safe_paste() {
        let events = events_for(&[
            "Reply with ".to_owned(),
            "OK".to_owned(),
            "Enter".to_owned(),
        ]);
        assert_eq!(events.len(), 2, "got {events:?}");
        assert_eq!(
            events[0],
            InputEvent::Paste(PasteEvent {
                trust: PasteTrust::Trusted,
                data: b"Reply with OK".to_vec(),
            })
        );
        assert!(matches!(events[1], InputEvent::Key(_)));
    }

    #[test]
    fn literal_text_without_enter_remains_character_keys() {
        let events = events_for(&["ab".to_owned()]);
        assert_eq!(events.len(), 2, "got {events:?}");
        assert!(
            events
                .iter()
                .all(|event| matches!(event, InputEvent::Key(_)))
        );
    }
}
