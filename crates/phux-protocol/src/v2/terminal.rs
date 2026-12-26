//! What the terminal creator calls things, for its clients and itself.
//!
//! None of this is in protocol 2. To it these are a creator's own names and
//! bytes, like any other's: they go in [`Opaque`](super::Opaque),
//! [`ViewOpen`](super::client::ViewOpen) and [`Input`](super::client::Input).

mod told;

pub use told::{Asked, Commands, Ended, NoteLevel, Notify};

use std::fmt;

use bytes::{BufMut as _, Bytes, BytesMut};
use serde::{Deserialize, Serialize};

use super::client::Act;
use super::{Activity, Open};
use crate::caps::{TerminalColor, TerminalDefaultColors};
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
/// Input as several events that go in with nothing between them: before each,
/// its length as 4 bytes, big endian ([`events_bytes`]).
pub const EVENTS: &str = "terminal.events/1";
/// Input that says what this viewer draws text in that has no color of its own,
/// for programs that ask ([`colors_bytes`]).
///
/// Whoever said it last is believed, so a viewer says it when it opens the
/// view, when they change, and when it gets the keyboard. It is not typing: its
/// act is [`Act::Focus`].
pub const COLORS: &str = "terminal.colors/1";
/// The event of a program that asks for a notification (OSC 9 or 777). Its body
/// is a [`Notify`]. Who listens later does not hear of it.
///
/// The method of the same name posts one. It is asked a [`Notify`] as
/// [`NOTIFY_BODY`], and the block then says this event.
pub const NOTIFY: &str = "notify";
/// How a [`Notify`] is written: JSON. The method and the event both use it.
pub const NOTIFY_BODY: &str = "terminal.notify/1";
/// The event of a shell that starts a command (OSC 133 C). Its body is empty.
pub const COMMAND_STARTED: &str = "command_started";
/// The event of a shell whose command is over (OSC 133 D). Its body is an
/// [`Ended`], as [`COMMAND_BODY`].
pub const COMMAND_FINISHED: &str = "command_finished";
/// How an [`Ended`] is written: JSON.
pub const COMMAND_BODY: &str = "terminal.command/1";
/// The method that asks a person a question, as a program does with its title.
/// It is asked an [`Asked`] as [`ASK_ARGS`]. Asking again under the same id
/// while that question is open replaces it.
pub const ASK: &str = "ask";
/// How an [`Asked`] is written: JSON.
pub const ASK_ARGS: &str = "terminal.ask/1";
/// The method by which an integration's hook says what the agent in a terminal
/// does. It is asked a [`Report`] as [`REPORT_ARGS`].
pub const REPORT: &str = "report";
/// How a [`Report`] is written: JSON.
pub const REPORT_ARGS: &str = "terminal.report/1";
/// The method by which an agent, or its hook, says which conversation it has.
///
/// It goes on with that one after the server was stopped or killed. It is asked
/// a [`Conversation`] as [`CONVERSATION_ARGS`] and returns [`SENT`].
pub const CONVERSATION: &str = "conversation";
/// How a [`Conversation`] is written: JSON.
pub const CONVERSATION_ARGS: &str = "terminal.conversation/1";
/// The event of a program that rings, without a body. Beside it, the server
/// keeps [`UnseenWhat::Bell`](super::UnseenWhat::Bell) until someone looks.
pub const BELL: &str = "bell";
/// The method that says what a terminal shows, as text. It is asked a
/// [`ScreenAsked`] and answers a `ScreenState` of phux-core, both in
/// [`SCREEN_JSON`].
pub const GET_SCREEN: &str = "GET_SCREEN";
/// How [`GET_SCREEN`] is asked and answers.
pub const SCREEN_JSON: &str = "terminal.screen/1";
/// The method that sends a program a signal it can go on after. Its arguments
/// are [`SIGNAL_ARGS`].
pub const SIGNAL: &str = "signal";
/// The method that sends one to end it, so it has to be confirmed. Its
/// arguments are the same.
pub const END: &str = "end";
/// How the arguments of both are written: [`SignalArgs`] as JSON.
pub const SIGNAL_ARGS: &str = "terminal.signal/1";
/// What both return, with no bytes: the signal was sent. What the program does
/// with it is not known.
pub const SENT: &str = "terminal.sent/1";
/// The method that answers a program which asked for the clipboard (OSC 52).
///
/// Its arguments are [`CLIPBOARD_ARGS`], and it returns [`SENT`]. A client calls it only when its person lets
/// that program read.
pub const CLIPBOARD: &str = "clipboard";
/// How those are written: [`ClipboardArgs`] as JSON.
pub const CLIPBOARD_ARGS: &str = "terminal.clipboard/1";
/// Most bytes of text in one answer.
pub const MOST_CLIPBOARD: usize = 1024 * 1024;
/// The note in the status of a terminal whose program is frozen.
pub const FROZEN: &str = "frozen";
/// What [`older_bytes`] starts with.
const OLDER: u8 = 1;

/// The most lines above the screen in a picture that nobody asked more of.
pub const USUAL_HISTORY: u32 = 5_000;

/// A conversation of an agent, as the agent itself names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    /// Whose it is, such as `claude`.
    pub provider: String,
    /// The name that the agent gave it.
    pub native_id: String,
    /// It is over. That is forgotten unless another one began meanwhile.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub closed: bool,
}

/// What the server sees of the program in a terminal: the `detail` of its
/// [`Status`](super::Status).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detail {
    /// The agent in it, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// And by its kind, which stays when it is called something else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_kind: Option<String>,
    /// What runs in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occupant: Option<Occupant>,
    /// The commands that are over in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commands: Option<Commands>,
}

/// What runs in a terminal, in the words of the 1.x record
/// `phux.pane-occupant/v1`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about one terminal"
)]
pub struct Occupant {
    /// The program in the foreground.
    pub foreground: String,
    /// That is the shell the terminal was started with.
    #[serde(default)]
    pub is_pane_shell: bool,
    /// More runs behind it.
    #[serde(default)]
    pub background: bool,
    /// It reads a password.
    #[serde(default)]
    pub password: bool,
    /// It reads whole lines, not keys.
    #[serde(default)]
    pub line_mode: bool,
    /// The icon it set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The file name of the script that a shell or interpreter runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// When the program in the foreground began, in Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<u64>,
    /// The last command that was typed, from a shell that marks its commands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Its exit status, once it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    /// Git's branch in the folder it is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

/// What [`GET_SCREEN`] is asked, as the 1.x command of that name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenAsked {
    /// Lines above the screen: none, 0 for all there are, or the last so many.
    pub scrollback: Option<u32>,
    /// Say how each cell looks too.
    pub cells: bool,
    /// How to render it as well; 0 is not at all.
    pub format: u8,
}

/// What an agent does, as the hook that its integration installed says it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// Working, waiting for a person, or done. Only the program and its screen
    /// say that it is idle.
    pub activity: Open<Activity>,
    /// The server alone says this: whether the agent has a session that is
    /// open. What that says goes over what the screen shows, until it is not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<bool>,
}

/// What to send a program, and what it started that is still in its process
/// group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignalArgs {
    /// Which.
    pub signal: Signal,
}

/// What a person's clipboard has.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardArgs {
    /// The text.
    pub text: String,
}

/// Never the text.
impl fmt::Debug for ClipboardArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut args = f.debug_struct("ClipboardArgs");
        args.field("bytes", &self.text.len()).finish()
    }
}

/// A signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Signal {
    /// As control and C would, for [`SIGNAL`].
    Interrupt,
    /// Stop where it is, for [`SIGNAL`].
    Freeze,
    /// Go on from there, for [`SIGNAL`].
    Resume,
    /// Ask it to end, for [`END`].
    Terminate,
    /// End it, for [`END`].
    Kill,
}

/// An event as [`EVENT`] has it. The body is the 1.x input event, with no
/// length before it. A body of another kind would be `terminal.event/2`.
///
/// It starts with one byte that says what it is, and all numbers are big
/// endian:
///
/// - 0, a key: `u32` action ([`KeyAction`]), `u32` key ([`PhysicalKey`]),
///   `u16` modifiers ([`ModSet`]), `u16` those that its text used up, one byte
///   whether it composes, its text, then the character it has without shift.
///   Both of the last are one byte, 0 when there is none, and after a 1 the
///   text as `u32` length and UTF-8, or the character as `u32`.
/// - 1, the pointer: `u32` action ([`MouseAction`]), `u32` button
///   ([`MouseButton`]), `u16` modifiers, then `x` and `y` as `f64`, in pixels
///   from the corner of the screen.
/// - 2, focus: one byte, 0 when it came and 1 when it left.
/// - 3, a paste: one byte, 0 when the client vouches for it and 1 when not,
///   then `u32` length and the bytes.
///
/// `docs/spec/wire-schema-2.json` has this too, with the number of every key,
/// and `frames.txt` beside the tests of `phux-wire-fixtures` has one of each.
///
/// [`KeyAction`]: crate::input::key::KeyAction
/// [`PhysicalKey`]: crate::input::key::PhysicalKey
/// [`ModSet`]: crate::input::key::ModSet
/// [`MouseAction`]: crate::input::mouse::MouseAction
/// [`MouseButton`]: crate::input::mouse::MouseButton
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

/// Events, in order, as [`EVENTS`] has them.
#[must_use]
pub fn events_bytes(events: &[InputEvent]) -> Bytes {
    let mut out = BytesMut::new();
    for event in events {
        let event = event_bytes(event);
        // No event comes near that: a message is far shorter.
        out.put_u32(u32::try_from(event.len()).unwrap_or(u32::MAX));
        out.put_slice(&event);
    }
    out.freeze()
}

/// The events in these bytes, if they are at least one and nothing more.
#[must_use]
pub fn read_events(mut bytes: &[u8]) -> Option<Vec<InputEvent>> {
    let mut events = Vec::new();
    while !bytes.is_empty() {
        let (length, rest) = bytes.split_first_chunk()?;
        let length = usize::try_from(u32::from_be_bytes(*length)).ok()?;
        let (event, rest) = rest.split_at_checked(length)?;
        events.push(read_event(event)?);
        bytes = rest;
    }
    (!events.is_empty()).then_some(events)
}

/// Colors as [`COLORS`] has them: red, green and blue of the text, then of what
/// is behind it, a byte each.
#[must_use]
pub fn colors_bytes(colors: TerminalDefaultColors) -> Bytes {
    let (text, behind) = (colors.foreground, colors.background);
    Bytes::from(vec![text.r, text.g, text.b, behind.r, behind.g, behind.b])
}

/// The colors in these bytes, if they are that and nothing more.
#[must_use]
pub const fn read_colors(bytes: &[u8]) -> Option<TerminalDefaultColors> {
    let &[r, g, b, behind_r, behind_g, behind_b] = bytes else {
        return None;
    };
    Some(TerminalDefaultColors {
        foreground: TerminalColor { r, g, b },
        background: TerminalColor {
            r: behind_r,
            g: behind_g,
            b: behind_b,
        },
    })
}

/// What a viewer of [`VT`] sends up (`VIEW_UP`) for more history: 1, then
/// how many lines above the screen, big endian. 0 is all there are.
///
/// One picture with that much comes, or with as much as fits. Those after it
/// have as much as any.
#[must_use]
pub fn older_bytes(lines: u32) -> Bytes {
    let mut out = BytesMut::with_capacity(5);
    out.put_u8(OLDER);
    out.put_u32(lines);
    out.freeze()
}

/// How many lines these bytes ask for, if that is what they do.
#[must_use]
pub fn read_older(bytes: &[u8]) -> Option<u32> {
    let lines = bytes.strip_prefix(&[OLDER])?;
    Some(u32::from_be_bytes(lines.try_into().ok()?))
}

/// What the screen starts with in a picture in [`VT`], after the lines above it:
/// a reset, an empty screen, and the cursor at its first cell.
const SCREEN_STARTS: &[u8] = b"\x1b[!p\x1b[2J\x1b[H";

/// The part of a picture in [`VT`] that draws the screen, without the lines
/// above it. All of it when it can't be told.
#[must_use]
pub fn screen_of(picture: &[u8]) -> &[u8] {
    let mut places = picture.windows(SCREEN_STARTS.len());
    let at = places.rposition(|place| place == SCREEN_STARTS);
    &picture[at.unwrap_or(0)..]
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
    use super::{
        act_of, event_bytes, events_bytes, older_bytes, read_event, read_events, read_older,
    };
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

    #[test]
    fn several_events_are_read_as_they_were_written() {
        let focus = InputEvent::Focus(FocusEvent::Gained);
        let events = [key(), focus, key()];
        let bytes = events_bytes(&events);
        assert_eq!(read_events(&bytes).as_deref(), Some(&events[..]));
        for cut in 1..bytes.len() {
            let some = read_events(&bytes[..cut]);
            assert!(some.is_none_or(|some| some.len() < events.len()), "{cut}");
        }
        assert_eq!(read_events(&[]), None);
        assert_eq!(read_events(&[0, 0, 0, 0]), None);
        assert_eq!(read_events(&[255; 9]), None);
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
    fn older_lines_are_asked_for_in_five_bytes() {
        assert_eq!(&older_bytes(0x0102)[..], [1, 0, 0, 1, 2]);
        assert_eq!(read_older(&older_bytes(0)), Some(0));
        let others: [&[u8]; 5] = [
            &[],
            &[1],
            &[1, 0, 0, 1],
            &[1, 0, 0, 0, 1, 2],
            &[2, 0, 0, 0, 1],
        ];
        for other in others {
            assert_eq!(read_older(other), None);
        }
    }

    #[test]
    fn only_keys_and_pastes_are_typing() {
        assert!(act_of(&key()).is_typing());
        assert_eq!(act_of(&InputEvent::Focus(FocusEvent::Lost)), Act::Focus);
        assert!(!act_of(&InputEvent::Focus(FocusEvent::Lost)).is_typing());
    }

    /// The method arguments are JSON, and a question with no suggestions
    /// leaves that field out.
    #[test]
    fn an_ask_and_a_note_keep_their_words() -> serde_json::Result<()> {
        let asked = super::Asked {
            id: "q1".to_owned(),
            question: "Go?".to_owned(),
            suggestions: vec!["yes".to_owned(), "no".to_owned()],
        };
        let text = serde_json::to_string(&asked)?;
        assert_eq!(serde_json::from_str::<super::Asked>(&text)?, asked);
        let bare = r#"{"id":"q1","question":"Go?"}"#;
        let bare: super::Asked = serde_json::from_str(bare)?;
        assert!(bare.suggestions.is_empty());
        let note = super::Notify {
            title: "built".to_owned(),
            body: Some("all of it".to_owned()),
            level: None,
        };
        let text = serde_json::to_string(&note)?;
        assert_eq!(serde_json::from_str::<super::Notify>(&text)?, note);
        assert!(!text.contains("null"));
        Ok(())
    }
}
