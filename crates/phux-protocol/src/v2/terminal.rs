//! What the terminal creator calls things, for its clients and itself.
//!
//! None of this is in protocol 2. To it these are a creator's own names and
//! bytes, like any other's: they go in [`Opaque`](super::Opaque),
//! [`ViewOpen`](super::client::ViewOpen) and [`Input`](super::client::Input).

use bytes::{Bytes, BytesMut};

use super::client::Act;
use crate::input::InputEvent;
use crate::wire::frame::{read_input_event, write_input_event};

/// The creator. A converted 1.x terminal has it too.
pub const CREATOR: &str = "phux.terminal";
/// The flavor that starts the person's shell.
pub const SHELL: &str = "shell";
/// The flavor that starts one command.
pub const COMMAND: &str = "command";
/// How its options are written: a 1.x launch as JSON, as conversion writes
/// them. No bytes at all is the shell, where the server runs.
pub const OPTIONS: &str = "v1.launch/1";
/// Its output.
pub const SCREEN: &str = "screen";
/// What the output is written in: what a terminal reads.
pub const VT: &str = "terminal.vt/1";
/// Input as bytes for the program, as a terminal would send them.
pub const TYPED: &str = "terminal.bytes/1";
/// Input as an event ([`event_bytes`]).
///
/// The terminal turns it into what the program asked for: which keys it wants told apart, whether it wants the
/// mouse, and whether pastes are bracketed. Only the terminal knows that.
pub const EVENT: &str = "terminal.event/1";

/// An event as [`EVENT`] has it. The body is the 1.x input event: its tag
/// byte, then the event, with no length before it. A body of another kind
/// would be `terminal.event/2`.
#[must_use]
pub fn event_bytes(event: &InputEvent) -> Bytes {
    let mut out = BytesMut::new();
    write_input_event(event, &mut out);
    out.freeze()
}

/// The event in these bytes, if they are one and nothing more.
#[must_use]
pub fn read_event(bytes: &[u8]) -> Option<InputEvent> {
    read_input_event(bytes)
}

/// What kind of input an event is to the server, which never reads it.
#[must_use]
pub const fn act_of(event: &InputEvent) -> Act {
    match event {
        InputEvent::Key(_) => Act::Typed,
        InputEvent::Paste(_) => Act::Pasted,
        InputEvent::Mouse(_) => Act::Pointer,
        InputEvent::Focus(_) => Act::Focus,
    }
}

#[cfg(test)]
mod tests {
    use super::{act_of, event_bytes, read_event};
    use crate::input::InputEvent;
    use crate::input::focus::FocusEvent;
    use crate::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};
    use crate::input::mouse::{MouseAction, MouseButton, MouseEvent};
    use crate::v2::client::Act;

    fn key() -> InputEvent {
        InputEvent::Key(KeyEvent {
            action: KeyAction::Press,
            key: PhysicalKey::A,
            mods: ModSet::CTRL,
            consumed_mods: ModSet::empty(),
            composing: false,
            text: Some("a".to_owned()),
            unshifted_codepoint: Some(97),
        })
    }

    #[test]
    fn an_event_comes_out_as_it_went_in() {
        for event in [key(), InputEvent::Focus(FocusEvent::Gained)] {
            assert_eq!(read_event(&event_bytes(&event)), Some(event));
        }
    }

    /// These bytes are promised to every client of `terminal.event/1`. If the
    /// 1.x codec changes, this format needs a writer of its own, not new
    /// bytes here.
    #[test]
    fn the_bytes_of_an_event_stay_as_they_are() {
        let ctrl_a: &[u8] = &[
            0, // a key
            0, 0, 0, 1, // pressed
            0, 0, 0, 20, // the A key
            0, 2, // with ctrl
            0, 0, // which the text does not use up
            0, // not composing
            1, 0, 0, 0, 1, b'a', // its text
            1, 0, 0, 0, 97, // without shift
        ];
        assert_eq!(&event_bytes(&key())[..], ctrl_a);
        let press: &[u8] = &[
            1, // the mouse
            0, 0, 0, 0, // pressed
            0, 0, 0, 1, // the left button
            0, 1, // with shift
            0x40, 0x04, 0, 0, 0, 0, 0, 0, // x 2.5
            0x40, 0x34, 0, 0, 0, 0, 0, 0, // y 20
        ];
        let event = InputEvent::Mouse(MouseEvent {
            action: MouseAction::Press,
            button: MouseButton::Left,
            mods: ModSet::SHIFT,
            x: 2.5,
            y: 20.0,
        });
        assert_eq!(&event_bytes(&event)[..], press);
        assert_eq!(read_event(press), Some(event));
    }

    #[test]
    fn half_an_event_or_more_than_one_is_none() {
        let mut bytes = event_bytes(&key()).to_vec();
        assert_eq!(read_event(&bytes[..bytes.len() - 1]), None);
        bytes.push(0);
        assert_eq!(read_event(&bytes), None);
        assert_eq!(read_event(&[]), None);
        assert_eq!(read_event(&[200]), None);
    }

    #[test]
    fn only_keys_and_pastes_are_typing() {
        assert!(act_of(&key()).is_typing());
        assert_eq!(act_of(&InputEvent::Focus(FocusEvent::Lost)), Act::Focus);
        assert!(!act_of(&InputEvent::Focus(FocusEvent::Lost)).is_typing());
    }
}
