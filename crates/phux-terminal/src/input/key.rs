//! Wire `KeyEvent` -> libghostty `key::Event` plus a per-pane encoder. The
//! wire atoms are libghostty's own types, so only composition
//! happens here.

use libghostty_vt::{
    Error, Terminal as GhosttyTerminal,
    key::{
        Encoder as LgKeyEncoder, EncoderOptions, Event as LgKeyEvent, KittyKeyFlags, OptionAsAlt,
    },
};
use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};
use phux_vt::input::ToGhostty as _;

/// Build a libghostty `key::Event` from a wire `KeyEvent`; fallible only
/// through libghostty's allocator.
fn key_event_to_libghostty(ev: &KeyEvent) -> Result<LgKeyEvent<'static>, Error> {
    let mut out = LgKeyEvent::new()?;
    out.set_action(ev.action.to_ghostty())
        .set_key(ev.key.to_ghostty())
        .set_mods(ev.mods.to_ghostty())
        .set_consumed_mods(ev.consumed_mods.to_ghostty())
        .set_composing(ev.composing)
        .set_utf8(ev.text.clone());
    if let Some(cp) = ev.unshifted_codepoint
        && let Some(ch) = char::from_u32(cp)
    {
        out.set_unshifted_codepoint(ch);
    }
    Ok(out)
}

/// Per-pane key encoder: one libghostty encoder plus a reused buffer, so
/// encoder state reflects only that pane's terminal.
#[derive(Debug)]
pub struct PerTerminalKeyEncoder {
    encoder: LgKeyEncoder<'static>,
    buf: Vec<u8>,
}

impl PerTerminalKeyEncoder {
    /// Construct a new per-pane key encoder with a fresh libghostty allocator.
    pub fn new() -> Result<Self, Error> {
        Ok(Self {
            encoder: LgKeyEncoder::new()?,
            buf: Vec::with_capacity(32),
        })
    }

    /// Encode a wire key event into PTY bytes, with options refreshed from
    /// `terminal`'s current modes. The slice is valid until the next call.
    pub fn encode(
        &mut self,
        event: &KeyEvent,
        terminal: &GhosttyTerminal<'_>,
    ) -> Result<&[u8], Error> {
        let options = self.options_from_terminal(terminal)?;
        self.encode_with_options(event, options)
    }

    pub(crate) fn options_from_terminal(
        &mut self,
        terminal: &GhosttyTerminal<'_>,
    ) -> Result<EncoderOptions, Error> {
        self.encoder.set_options_from_terminal(terminal);
        self.encoder.options()
    }

    /// Encode from an exact terminal-derived `Send` option snapshot.
    ///
    /// A legacy printable press or repeat is copied straight from `text`.
    /// That subset is byte-identical to libghostty and skips allocating a
    /// key event. Releases, modifiers, keypad keys, and any protocol that
    /// rewrites the byte (kitty, modifyOtherKeys) stay on libghostty, except
    /// the legacy Ctrl+[, Ctrl+I and Ctrl+M, which become ESC, HT and CR.
    pub fn encode_with_options(
        &mut self,
        event: &KeyEvent,
        options: EncoderOptions,
    ) -> Result<&[u8], Error> {
        if let Some(bytes) = legacy_printable(event, options)
            .map(str::as_bytes)
            .or_else(|| legacy_ctrl_c0(event, options))
        {
            self.buf.clear();
            self.buf.extend_from_slice(bytes);
            return Ok(&self.buf);
        }
        let lg_event = key_event_to_libghostty(event)?;
        // The client already chose: an Alt bit on the wire is Meta, and
        // Option-composed text (å) arrives as text without it. libghostty's
        // default would drop the ESC on a macOS host.
        self.encoder
            .set_options(options)
            .set_macos_option_as_alt(OptionAsAlt::True);
        self.buf.clear();
        self.encoder.encode_to_vec(&lg_event, &mut self.buf)?;
        Ok(&self.buf)
    }
}

/// Lock bits that do not change the bytes of a legacy printable key.
const LOCK_MODS: ModSet =
    ModSet::from_bits_truncate(ModSet::CAPS_LOCK.bits() | ModSet::NUM_LOCK.bits());

/// UTF-8 libghostty would emit unchanged for a legacy press or repeat.
///
/// `None` means the caller must use the full encoder. The text is borrowed
/// from `event` and contains no C0, DEL, or macOS function-key PUA.
#[must_use]
pub fn legacy_printable(event: &KeyEvent, options: EncoderOptions) -> Option<&str> {
    if event.composing || !matches!(event.action, KeyAction::Press | KeyAction::Repeat) {
        return None;
    }
    if options.kitty_flags != KittyKeyFlags::DISABLED
        || options.modify_other_keys_state_2
        || options.keypad_key_application
    {
        return None;
    }
    if !event.mods.difference(LOCK_MODS).is_empty()
        || !event.consumed_mods.difference(LOCK_MODS).is_empty()
    {
        return None;
    }
    let key = event.key as u32;
    if (PhysicalKey::Numpad0 as u32..=PhysicalKey::NumpadPageDown as u32).contains(&key) {
        return None;
    }
    let text = event.text.as_deref()?;
    if text.is_empty()
        || text.bytes().any(|byte| byte < 0x20 || byte == 0x7f)
        || text
            .chars()
            .any(|ch| ('\u{F700}'..='\u{F8FF}').contains(&ch))
    {
        return None;
    }
    Some(text)
}

/// ESC, HT or CR for a legacy Ctrl+[, Ctrl+I or Ctrl+M press or repeat,
/// ESC-prefixed when Alt is held too.
///
/// libghostty leaves `[`, `i` and `m` out of its Ctrl table so a protocol
/// can tell them from Escape, Tab and Enter, which with no protocol on
/// drops the key (no text) or writes a CSI u the program cannot read.
/// Like libghostty's other C0 chords, Alt prefixes ESC whatever DEC 1036 says.
fn legacy_ctrl_c0(event: &KeyEvent, options: EncoderOptions) -> Option<&'static [u8]> {
    let mods = event.mods.difference(LOCK_MODS);
    if event.composing
        || !matches!(event.action, KeyAction::Press | KeyAction::Repeat)
        || options.kitty_flags != KittyKeyFlags::DISABLED
        || options.modify_other_keys_state_2
        || (mods != ModSet::CTRL && mods != ModSet::CTRL | ModSet::ALT)
    {
        return None;
    }
    let base = event
        .unshifted_codepoint
        .and_then(char::from_u32)
        .or(match event.key {
            PhysicalKey::BracketLeft => Some('['),
            PhysicalKey::I => Some('i'),
            PhysicalKey::M => Some('m'),
            _ => None,
        })?;
    let bytes: &'static [u8] = match base {
        '[' => b"\x1b\x1b",
        'i' => b"\x1b\t",
        'm' => b"\x1b\r",
        _ => return None,
    };
    Some(if mods.contains(ModSet::ALT) {
        bytes
    } else {
        &bytes[1..]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use libghostty_vt::key::{Action, Key, Mods};
    use phux_protocol::input::key::{KeyAction, ModSet, PhysicalKey};
    use phux_vt::input::FromGhostty as _;

    /// The phux-owned wire atoms stay in lockstep with libghostty's.
    #[test]
    fn atoms_round_trip_libghostty() {
        for (pa, la) in [
            (KeyAction::Press, Action::Press),
            (KeyAction::Release, Action::Release),
            (KeyAction::Repeat, Action::Repeat),
        ] {
            assert_eq!(pa.to_ghostty(), la);
            assert_eq!(KeyAction::from_ghostty(la), pa);
        }
        assert_eq!(PhysicalKey::A.to_ghostty(), Key::A);
        assert_eq!(PhysicalKey::from_ghostty(Key::A), PhysicalKey::A);
        assert_eq!(
            (ModSet::CTRL | ModSet::SHIFT).to_ghostty(),
            Mods::CTRL | Mods::SHIFT
        );
    }

    fn plain(action: KeyAction, text: Option<&str>, mods: ModSet) -> KeyEvent {
        KeyEvent {
            action,
            key: PhysicalKey::A,
            mods,
            consumed_mods: ModSet::empty(),
            composing: false,
            text: text.map(str::to_owned),
            unshifted_codepoint: text.and_then(|value| value.chars().next()).map(u32::from),
        }
    }

    fn default_options() -> EncoderOptions {
        EncoderOptions {
            cursor_key_application: false,
            keypad_key_application: false,
            ignore_keypad_with_numlock: false,
            alt_esc_prefix: false,
            modify_other_keys_state_2: false,
            kitty_flags: KittyKeyFlags::DISABLED,
            backarrow_key_mode: false,
        }
    }

    fn libghostty_bytes(event: &KeyEvent, options: EncoderOptions) -> Vec<u8> {
        let mut encoder = LgKeyEncoder::new().expect("encoder");
        encoder
            .set_options(options)
            .set_macos_option_as_alt(OptionAsAlt::True);
        let lg = key_event_to_libghostty(event).expect("event");
        let mut buf = Vec::new();
        encoder.encode_to_vec(&lg, &mut buf).expect("encode");
        buf
    }

    /// Alt on the wire is Meta on every host, macOS included: ESC b is
    /// readline's backward-word (Rune's Option+Left).
    #[test]
    fn alt_letter_is_esc_prefixed() {
        let terminal = GhosttyTerminal::new(80, 24).expect("terminal");
        let mut event = plain(KeyAction::Press, Some("b"), ModSet::ALT);
        event.key = PhysicalKey::B;
        let mut enc = PerTerminalKeyEncoder::new().expect("encoder");
        assert_eq!(enc.encode(&event, &terminal).expect("encode"), b"\x1bb");
    }

    #[test]
    fn legacy_printable_press_and_repeat_copy_the_text() {
        let options = default_options();
        for action in [KeyAction::Press, KeyAction::Repeat] {
            let event = plain(action, Some("a"), ModSet::empty());
            let mut enc = PerTerminalKeyEncoder::new().expect("encoder");
            assert_eq!(
                enc.encode_with_options(&event, options).expect("encode"),
                b"a"
            );
        }
        let locked = plain(
            KeyAction::Press,
            Some("é"),
            ModSet::CAPS_LOCK | ModSet::NUM_LOCK,
        );
        let mut enc = PerTerminalKeyEncoder::new().expect("encoder");
        let encoded = enc.encode_with_options(&locked, options).expect("encode");
        assert_eq!(encoded, "é".as_bytes());
        assert_eq!(encoded, libghostty_bytes(&locked, options));
    }

    #[test]
    fn a_release_with_text_does_not_take_the_fast_path() {
        let options = default_options();
        let event = plain(KeyAction::Release, Some("a"), ModSet::empty());
        let mut enc = PerTerminalKeyEncoder::new().expect("encoder");
        assert_eq!(
            enc.encode_with_options(&event, options).expect("encode"),
            b""
        );
    }

    #[test]
    fn protocol_and_modifier_modes_stay_on_libghostty() {
        let event = plain(KeyAction::Press, Some("a"), ModSet::empty());
        let mut kitty = default_options();
        kitty.kitty_flags = KittyKeyFlags::DISAMBIGUATE;
        let mut modify = default_options();
        modify.modify_other_keys_state_2 = true;
        let mut keypad = default_options();
        keypad.keypad_key_application = true;
        let shifted = plain(KeyAction::Press, Some("A"), ModSet::SHIFT);
        let composing = KeyEvent {
            composing: true,
            ..plain(KeyAction::Press, Some("'"), ModSet::empty())
        };
        let numpad = KeyEvent {
            key: PhysicalKey::Numpad1,
            ..plain(KeyAction::Press, Some("1"), ModSet::NUM_LOCK)
        };
        for (name, options, event) in [
            ("kitty", kitty, event.clone()),
            ("modifyOtherKeys", modify, event.clone()),
            ("keypad", keypad, event),
            ("shift", default_options(), shifted),
            ("composing", default_options(), composing),
            ("numpad", default_options(), numpad),
        ] {
            let mut enc = PerTerminalKeyEncoder::new().expect("encoder");
            assert_eq!(
                enc.encode_with_options(&event, options)
                    .expect("encode")
                    .to_vec(),
                libghostty_bytes(&event, options),
                "{name}"
            );
        }
    }

    /// Ctrl+J must reach the PTY as LF (0x0A), distinct from Enter's CR.
    #[test]
    fn encodes_ctrl_j_to_line_feed() {
        let terminal = GhosttyTerminal::new(80, 24).expect("Terminal::new");
        let mut enc = PerTerminalKeyEncoder::new().expect("encoder");
        let ev = KeyEvent {
            action: KeyAction::Press,
            key: PhysicalKey::J,
            mods: ModSet::CTRL,
            consumed_mods: ModSet::CTRL,
            composing: false,
            text: None,
            unshifted_codepoint: Some(u32::from('j')),
        };
        assert_eq!(enc.encode(&ev, &terminal).expect("encode"), b"\n");
    }

    /// With no keyboard protocol, Ctrl+[, Ctrl+I and Ctrl+M reach the PTY
    /// as ESC, HT and CR (ESC-prefixed with Alt) whether or not the client
    /// sent text; kitty and modifyOtherKeys keep libghostty's CSI u.
    #[test]
    fn legacy_ctrl_bracket_i_m_encode_to_c0() {
        for (key, ch, byte) in [
            (PhysicalKey::BracketLeft, '[', 0x1b),
            (PhysicalKey::I, 'i', b'\t'),
            (PhysicalKey::M, 'm', b'\r'),
        ] {
            for (mods, expected) in [
                (ModSet::CTRL, vec![byte]),
                (ModSet::CTRL | ModSet::ALT, vec![0x1b, byte]),
            ] {
                for text in [None, Some(ch.to_string())] {
                    let event = KeyEvent {
                        action: KeyAction::Press,
                        key,
                        mods,
                        consumed_mods: ModSet::empty(),
                        composing: false,
                        text,
                        unshifted_codepoint: Some(u32::from(ch)),
                    };
                    let mut enc = PerTerminalKeyEncoder::new().expect("encoder");
                    for alt_esc_prefix in [false, true] {
                        let mut legacy = default_options();
                        legacy.alt_esc_prefix = alt_esc_prefix;
                        assert_eq!(
                            enc.encode_with_options(&event, legacy).expect("encode"),
                            expected,
                            "{ch} {mods:?} {:?}",
                            event.text
                        );
                    }
                    let mut kitty = default_options();
                    kitty.kitty_flags = KittyKeyFlags::DISAMBIGUATE;
                    let mut modify = default_options();
                    modify.modify_other_keys_state_2 = true;
                    for options in [kitty, modify] {
                        assert_eq!(
                            enc.encode_with_options(&event, options)
                                .expect("encode")
                                .to_vec(),
                            libghostty_bytes(&event, options),
                            "{ch} {mods:?}"
                        );
                    }
                }
            }
        }
    }
}
