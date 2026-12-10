//! Properties for fixed send-keys bugs. Each property names the fix it
//! guards and fails on that fix's parent.
use super::*;
use proptest::prelude::*;

/// What a pane with no keyboard protocol reads for `events`, through the
/// server's key encoder.
fn legacy_pane_bytes(events: &[InputEvent]) -> Vec<u8> {
    let terminal = libghostty_vt::Terminal::new(80, 24).expect("terminal");
    let mut encoder = phux_terminal::input::PerTerminalKeyEncoder::new().expect("encoder");
    events
        .iter()
        .flat_map(|event| match event {
            InputEvent::Key(key) => encoder.encode(key, &terminal).expect("encode").to_vec(),
            other => panic!("expected a key, got {other:?}"),
        })
        .collect()
}

/// xterm's control byte for Ctrl plus `c`, written out independently of
/// the code under test: `@`, letters and `[ \ ] ^ _` drop to C0, `/` is
/// `_`, `?` is DEL, `2` is NUL, `3`-`7` are ESC to US and `8` is DEL.
fn xterm_ctrl(c: char) -> Option<u8> {
    match c.to_ascii_uppercase() {
        '@' | 'A'..='Z' | '[' | '\\' | ']' | '^' | '_' => Some(c.to_ascii_uppercase() as u8 - 0x40),
        '/' | '7' => Some(0x1f),
        '?' | '8' => Some(0x7f),
        '2' => Some(0x00),
        '3' => Some(0x1b),
        '4' => Some(0x1c),
        '5' => Some(0x1d),
        '6' => Some(0x1e),
        _ => None,
    }
}

/// The events typing `text` character by character would produce.
fn typed(text: &str) -> Vec<InputEvent> {
    let mut parser = StdinParser::default();
    let mut events = parser.feed(text.as_bytes());
    events.extend(parser.flush());
    events
}

fn one(spec: &str) -> Vec<String> {
    vec![spec.to_owned()]
}

/// `name` with each ASCII letter's case set by `upper`.
fn recase(name: &str, upper: &[bool]) -> String {
    name.chars()
        .zip(upper.iter().chain(std::iter::repeat(&false)))
        .map(|(c, up)| {
            if *up {
                c.to_ascii_uppercase()
            } else {
                c.to_ascii_lowercase()
            }
        })
        .collect()
}

/// Every name an argument may spell a key with: the `[keybindings]` names,
/// the tmux aliases, and F1-F24.
fn every_key_name() -> Vec<String> {
    key_names()
        .map(|(name, _)| name.to_owned())
        .chain((1..=24).map(|n| format!("F{n}")))
        .collect()
}

/// A run of `C-`, `M-` and `S-` prefixes, each at most once, in any order
/// and case.
fn modifier_prefix() -> impl Strategy<Value = String> {
    (
        proptest::sample::subsequence(vec!["C-", "M-", "S-"], 0..=3).prop_shuffle(),
        any::<bool>(),
    )
        .prop_map(|(mods, lower)| {
            let prefix = mods.concat();
            if lower {
                prefix.to_ascii_lowercase()
            } else {
                prefix
            }
        })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    /// `C-<c>` that send-keys accepts reaches a legacy pane as xterm's
    /// control byte for `c`, and `C-M-<c>` as ESC and that byte.
    ///
    /// Fix 80be99134 (#3315): send-keys masked every character with 0x1f,
    /// so `C-/` went out as Ctrl+O (0x0f) and `C-1` as 0x11.
    #[test]
    fn an_accepted_ctrl_chord_reaches_a_legacy_pane_as_xterms_control_byte(
        c in (0x21u8..=0x7e).prop_map(char::from),
        meta in any::<bool>(),
    ) {
        let spec = format!("{}{c}", if meta { "C-M-" } else { "C-" });
        prop_assume!(check_keys(&one(&spec)).is_ok());
        let expected: Vec<u8> =
            xterm_ctrl(c).map_or_default(|byte| if meta { vec![0x1b, byte] } else { vec![byte] });
        prop_assert_eq!(legacy_pane_bytes(&events_for(&one(&spec))), expected, "{}", spec);
    }

    /// send-keys accepts `C-<c>` exactly when xterm has a control byte for
    /// `c`; any other character is refused before anything is sent.
    ///
    /// Fix 089c8dca1 (#3378): `C-2` to `C-8` were refused though xterm
    /// sends NUL, ESC..US and DEL for them.
    #[test]
    fn a_ctrl_chord_is_accepted_exactly_when_xterm_has_a_control_byte(
        c in (0x21u8..=0x7e).prop_map(char::from),
    ) {
        let spec = format!("C-{c}");
        prop_assert_eq!(check_keys(&one(&spec)).is_ok(), xterm_ctrl(c).is_some(), "{}", spec);
    }

    /// Every key name, in any case and under any modifiers, is a key: it is
    /// accepted and never typed into the pane as its letters.
    ///
    /// Fix 8a63e3239 (#3286): F1, PageUp, PPage, NPage, Delete, DC, BTab and
    /// C-Space were typed as literal text and send-keys exited 0.
    #[test]
    fn every_key_name_is_a_key_in_any_case_under_any_modifiers(
        name in proptest::sample::select(every_key_name()),
        upper in proptest::collection::vec(any::<bool>(), 12),
        prefix in modifier_prefix(),
    ) {
        let spec = format!("{prefix}{}", recase(&name, &upper));
        prop_assert_eq!(check_keys(&one(&spec)), Ok(()), "{}", spec);
        let events = events_for(&one(&spec));
        prop_assert_ne!(&events, &typed(&spec), "{} was typed as text", spec);
    }

    /// A capitalised word one letter off a key name of four or more
    /// letters is refused, not typed into the pane.
    ///
    /// Fix 8a63e3239 (#3286): `PageUpp` and other typos landed in the shell.
    #[test]
    fn a_capitalised_one_letter_typo_of_a_key_name_is_refused(
        name in proptest::sample::select(every_key_name()),
        at in any::<proptest::sample::Index>(),
        letter in b'a'..=b'z',
    ) {
        prop_assume!(name.len() >= 4 && name.starts_with(|c: char| c.is_ascii_uppercase()));
        // Change one letter after the first, so the word keeps its capital.
        let at = 1 + at.index(name.len() - 1);
        let mut typo = name.clone().into_bytes();
        prop_assume!(!typo[at].eq_ignore_ascii_case(&letter));
        typo[at] = letter;
        let typo = String::from_utf8(typo).expect("ascii");
        prop_assume!(!every_key_name().iter().any(|key| key.eq_ignore_ascii_case(&typo)));
        prop_assert!(check_keys(&one(&typo)).is_err(), "{} (from {}) was accepted", typo, name);
    }
}
