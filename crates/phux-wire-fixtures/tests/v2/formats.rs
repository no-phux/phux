//! What the formats inside protocol 2 are: bytes that it only carries, and
//! that a client of a terminal has to write.

use std::fmt::Write as _;

use phux_protocol::caps::{TerminalColor, TerminalDefaultColors};
use phux_protocol::input::InputEvent;
use phux_protocol::input::focus::FocusEvent;
use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};
use phux_protocol::input::mouse::{MouseAction, MouseButton, MouseEvent};
use phux_protocol::input::paste::{PasteEvent, PasteTrust};
use phux_protocol::v2::terminal::{
    COLORS, EVENT, VT, colors_bytes, event_bytes, older_bytes, read_colors, read_event,
};
use serde_json::{Map, Value, json};

/// Every choice of a number from 0, with its number.
fn numbered<T: std::fmt::Debug>(read: impl Fn(u32) -> Option<T>) -> Value {
    let all = (0..1000).filter_map(|n| Some((format!("{:?}", read(n)?), json!(n))));
    Value::Object(all.collect::<Map<_, _>>())
}

pub fn schema() -> Value {
    let mods = ModSet::all().iter_names();
    let mods = mods.map(|(name, bit)| (name.to_owned(), json!(bit.bits())));
    json!({
        EVENT: {
            "doc": [
                "Input as an event, in INPUT. One byte says what it is, then its parts follow in this order with nothing between them. Nothing may be left over.",
                "`text` is u32 length and UTF-8, `bytes` u32 length and the bytes. A part with ? is one byte: 0, or 1 and then the part. A bool is one byte, 0 or 1.",
                "`consumed` are the modifiers that `text` used up. `unshifted` is the character of the key without shift. `x` and `y` are pixels from the corner of the screen."
            ],
            "0 key": ["action: u32", "key: u32", "mods: u16", "consumed: u16", "composing: bool", "text: text?", "unshifted: u32?"],
            "1 pointer": ["action: u32", "button: u32", "mods: u16", "x: f64", "y: f64"],
            "2 focus": ["left: u8, 0 when it came and 1 when it left"],
            "3 paste": ["untrusted: u8, 0 when the client vouches for it and 1 when not", "text: bytes"],
            "mods": mods.collect::<Map<_, _>>(),
            "key actions": numbered(|n| KeyAction::try_from(n).ok()),
            "keys": numbered(|n| PhysicalKey::try_from(n).ok()),
            "pointer actions": numbered(|n| MouseAction::try_from(n).ok()),
            "buttons": numbered(|n| MouseButton::try_from(n).ok()),
        },
        COLORS: {
            "doc": [
                "What a viewer draws text in that has no color of its own, for programs that ask, in INPUT with the act of focus: red, green and blue of the text, then of what is behind it, a byte each.",
                "Whoever said it last is believed. Send it when the view opens, when they change, and when the view gets the keyboard."
            ],
        },
        VT: {
            "doc": [
                "Output as a terminal reads it. A picture is the lines above the screen, then the screen.",
                "To have more lines above the screen, send VIEW_UP with the byte 1 and a u32: how many, or 0 for all. One picture comes with that many, or with as many as fit, before the view ends because its program did. Others may come before and after it. CUT_BEGIN.leaves_out says whether there are more."
            ],
        },
    })
}

fn events() -> [(&'static str, InputEvent); 7] {
    let key = |key, mods, text: Option<&str>, unshifted_codepoint| {
        InputEvent::Key(KeyEvent {
            action: KeyAction::Press,
            key,
            mods,
            consumed_mods: ModSet::empty(),
            composing: false,
            text: text.map(str::to_owned),
            unshifted_codepoint,
        })
    };
    let pointer = |action, button, x, y| {
        let mods = ModSet::empty();
        InputEvent::Mouse(MouseEvent {
            action,
            button,
            mods,
            x,
            y,
        })
    };
    [
        (
            "key",
            key(PhysicalKey::A, ModSet::empty(), Some("a"), Some(97)),
        ),
        ("key", key(PhysicalKey::C, ModSet::CTRL, None, Some(99))),
        (
            "key",
            key(PhysicalKey::ArrowUp, ModSet::empty(), None, None),
        ),
        (
            "pointer",
            pointer(MouseAction::Press, MouseButton::Left, 2.5, 20.0),
        ),
        (
            "pointer",
            pointer(MouseAction::Motion, MouseButton::Unknown, 0.0, 0.0),
        ),
        ("focus", InputEvent::Focus(FocusEvent::Lost)),
        (
            "paste",
            InputEvent::Paste(PasteEvent {
                trust: PasteTrust::Untrusted,
                data: b"two\nlines".to_vec(),
            }),
        ),
    ]
}

/// One of each, as `frames.txt` has them.
pub fn vectors() -> String {
    let mut out = String::new();
    let mut put = |format: &str, name: &str, bytes: &[u8]| {
        let hex = bytes.iter().fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        });
        let _ = writeln!(out, "{format} {name}\n  {hex}");
    };
    for (name, event) in events() {
        let bytes = event_bytes(&event);
        assert_eq!(read_event(&bytes), Some(event), "{name}");
        put(EVENT, name, &bytes);
    }
    let colors = TerminalDefaultColors {
        foreground: TerminalColor { r: 1, g: 2, b: 3 },
        background: TerminalColor {
            r: 250,
            g: 251,
            b: 252,
        },
    };
    let bytes = colors_bytes(colors);
    assert_eq!(read_colors(&bytes), Some(colors));
    assert_eq!(read_colors(&bytes[1..]), None);
    put(COLORS, "colors", &bytes);
    put(VT, "older", &older_bytes(20_000));
    out
}
