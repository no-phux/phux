//! Properties for fixed input bugs: each one runs the keystroke through
//! the whole path, host bytes → [`StdinParser`] → the server's key encoder
//! for a pane with no keyboard protocol, and checks what the program reads.
//!
//! Each property names the fix it guards and fails on that fix's parent.
use super::*;
use libghostty_vt::key::KittyKeyFlags;
use proptest::prelude::*;

/// What a pane with no keyboard protocol reads for `events`, through the
/// server's key encoder. Anything other than a key is a failure.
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

/// The events a fresh parser yields for `bytes`, flushed.
fn parse_all(bytes: &[u8]) -> Vec<InputEvent> {
    let mut parser = StdinParser::new();
    let mut events = parser.feed(bytes);
    events.extend(parser.flush());
    events
}

/// The bytes a host under phux's kitty flags (disambiguate and
/// report-alternates) writes for `ev`.
fn kitty_host_bytes(ev: &KeyEvent) -> Vec<u8> {
    use libghostty_vt::key::{Encoder, EncoderOptions, Event};
    use phux_vt::input::ToGhostty as _;
    let term = libghostty_vt::Terminal::new(80, 24).expect("terminal");
    let mut opts = EncoderOptions::from_terminal(&term).expect("options");
    opts.kitty_flags = KittyKeyFlags::DISAMBIGUATE | KittyKeyFlags::REPORT_ALTERNATES;
    let mut enc = Encoder::new().expect("encoder");
    enc.set_options(opts);
    let mut lg = Event::new().expect("event");
    lg.set_action(ev.action.to_ghostty())
        .set_key(ev.key.to_ghostty())
        .set_mods(ev.mods.to_ghostty())
        .set_consumed_mods(ev.consumed_mods.to_ghostty())
        .set_utf8(ev.text.clone());
    if let Some(c) = ev.unshifted_codepoint.and_then(char::from_u32) {
        lg.set_unshifted_codepoint(c);
    }
    let mut out = Vec::new();
    enc.encode_to_vec(&lg, &mut out).expect("encode");
    out
}

/// A Ctrl chord on a US layout: a letter or `[ \ ]`, with the control byte
/// every terminal sends for it.
fn ctrl_chord() -> impl Strategy<Value = (char, u8)> {
    prop_oneof![
        (b'a'..=b'z').prop_map(char::from),
        prop::sample::select(vec!['[', '\\', ']']),
    ]
    .prop_map(|c| (c, (c.to_ascii_uppercase() as u8) & 0x1f))
}

/// The Ctrl (or Ctrl+Alt) press of `c` a kitty host reports, with no text,
/// as Ghostty does for a Ctrl chord.
fn ctrl_press(c: char, mods: ModSet) -> KeyEvent {
    KeyEvent {
        unshifted_codepoint: Some(u32::from(c)),
        ..make_named_key(phux_client_core::keys::physical_key_for_char(c), mods)
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    /// A byte a legacy host sends reaches a legacy pane unchanged: C0
    /// controls, printable ASCII and DEL are all keys the server writes
    /// back as the same byte. ESC is left out: alone it waits for a
    /// sequence.
    ///
    /// Fix 80be99134 (#3315): NUL, 0x1c, 0x1e and 0x1f were dropped, so
    /// Ctrl+Space, Ctrl+\, Ctrl+^ and Ctrl+/ never reached the pane.
    #[test]
    fn a_legacy_host_byte_reaches_a_legacy_pane_unchanged(
        byte in (0u8..=0x7f).prop_filter("ESC opens a sequence", |b| *b != 0x1b),
    ) {
        let events = parse_all(&[byte]);
        prop_assert_eq!(legacy_pane_bytes(&events), vec![byte], "events {:?}", events);
    }

    /// A Ctrl chord a kitty host reports reaches a legacy pane as its
    /// control byte, whatever text the host attached.
    ///
    /// Fix 80be99134 (#3315): Ctrl+[, Ctrl+I and Ctrl+M became nothing or a
    /// CSI u the program could not read.
    #[test]
    fn a_kitty_hosts_ctrl_chord_reaches_a_legacy_pane_as_its_control_byte(
        (c, control) in ctrl_chord(),
    ) {
        let host = kitty_host_bytes(&ctrl_press(c, ModSet::CTRL));
        let events = parse_all(&host);
        prop_assert_eq!(legacy_pane_bytes(&events), vec![control], "host {:?}", host);
    }

    /// Ctrl+Alt adds an ESC in front of the same control byte.
    ///
    /// Fix 089c8dca1 (#3378): Ctrl+Alt+[, Ctrl+Alt+I and Ctrl+Alt+M were
    /// dropped or written as CSI u.
    #[test]
    fn a_kitty_hosts_ctrl_alt_chord_reaches_a_legacy_pane_as_esc_and_its_control_byte(
        (c, control) in ctrl_chord(),
    ) {
        let host = kitty_host_bytes(&ctrl_press(c, ModSet::CTRL | ModSet::ALT));
        let events = parse_all(&host);
        prop_assert_eq!(legacy_pane_bytes(&events), vec![0x1b, control], "host {:?}", host);
    }

    /// On a non-Latin layout the host reports the layout's own letter
    /// and, under report-alternates, the base-layout key; the chord acts on
    /// the base-layout key with its modifiers intact.
    ///
    /// Fix 465961233 (#2616): `CSI 1089::99;5u` (Russian С on the C key)
    /// mapped to no key, so Ctrl+С never interrupted.
    #[test]
    fn a_non_latin_chord_acts_on_its_base_layout_key(
        letter in prop_oneof![0x0430u32..=0x044f, 0x03b1u32..=0x03c9],
        base in b'a'..=b'z',
        (mods, kitty_mods) in prop::sample::select(vec![
            (ModSet::CTRL, 5),
            (ModSet::ALT, 3),
            (ModSet::CTRL | ModSet::ALT, 7),
            (ModSet::CTRL | ModSet::SHIFT, 6),
        ]),
    ) {
        let host = format!("\x1b[{letter}::{base};{kitty_mods}u");
        let events = parse_all(host.as_bytes());
        let base_key = phux_client_core::keys::physical_key_for_char(char::from(base));
        prop_assert!(
            matches!(
                events.as_slice(),
                [InputEvent::Key(key)] if key.key == base_key && key.mods == mods
            ),
            "{:?} decoded as {:?}",
            host,
            events
        );
    }
}
