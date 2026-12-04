//! How `--dry-run-input` names what it would do: inputs, grim targets and
//! native steps in words, not Rust syntax, with every coordinate, text and
//! key it would send.

use phux_client::tree::DocumentInput;

use super::super::surface_grim::Target;

pub(super) const fn yes_no(on: bool) -> &'static str {
    if on { "yes" } else { "no" }
}

/// `text` in single quotes, control and bidi characters escaped so a value
/// cannot rewrite the log line around it.
fn quoted(text: &str) -> String {
    let mut out = String::from("'");
    for ch in text.chars() {
        let bidi = matches!(ch, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
        if ch.is_control() || bidi {
            out.extend(ch.escape_default());
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

/// An input as a dry run prints it: what it is and what it carries.
pub(super) fn input_label(input: &DocumentInput) -> String {
    match input {
        DocumentInput::Navigate { url } => format!("navigate to {}", quoted(url)),
        DocumentInput::Click { x, y } => format!("click at {x},{y}"),
        DocumentInput::Type { text } => format!("type {}", quoted(text)),
        DocumentInput::Key { key } => format!("press the {} key", key.name()),
        DocumentInput::Scroll { dx, dy } => format!("scroll {dx},{dy}"),
        DocumentInput::Paste { text, chord } => {
            let then = if *chord {
                ", then press the paste chord"
            } else {
                ""
            };
            format!("paste {}{then}", quoted(text))
        }
        DocumentInput::CopyClipboard { reply } => format!("read the clipboard (reply {reply})"),
        DocumentInput::ClipboardText { reply, text } => match text {
            Ok(text) => format!("answer reply {reply} with clipboard text {}", quoted(text)),
            Err(why) => format!("answer reply {reply}: the clipboard is unreadable: {why}"),
        },
        DocumentInput::Activate { node } => format!("activate node {}", quoted(node)),
        DocumentInput::Drag { from, to } => {
            format!("drag from {},{} to {},{}", from.0, from.1, to.0, to.1)
        }
        DocumentInput::SelectAll => "select all".to_owned(),
        DocumentInput::CopySelection { reply, cut } => {
            let verb = if *cut { "cut" } else { "copy" };
            format!("{verb} the selection (reply {reply})")
        }
    }
}

/// What a dry run names a grim target by.
pub(super) fn target_label(target: &Target) -> String {
    match target {
        Target::Display(None) => "every display".to_owned(),
        Target::Display(Some(name)) => format!("display {}", quoted(name)),
        Target::Window(name) => format!("window {}", quoted(name)),
    }
}

/// Key codes as a list: `9, 10, 11`.
fn code_list(codes: &[u32]) -> String {
    codes
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// One native step, as a dry run prints it.
pub(super) fn op_label(op: &super::super::surface_wayland::Op) -> String {
    use super::super::surface_wayland::Op;
    match op {
        Op::Move { x, y, w, h } => format!("move the pointer to {x},{y} of {w}x{h}"),
        Op::Button(true) => "press the left button".to_owned(),
        Op::Button(false) => "release the left button".to_owned(),
        Op::Scroll { dx, dy } => format!("scroll {dx},{dy}"),
        Op::Keys {
            codes, mods, held, ..
        } => {
            let holding = if held.is_empty() {
                String::new()
            } else {
                format!(" holding key codes {}", code_list(held))
            };
            let mask = if *mods == 0 {
                String::new()
            } else {
                format!(" with modifier mask {mods:#x}")
            };
            format!("press key codes {}{holding}{mask}", code_list(codes))
        }
    }
}

#[cfg(test)]
mod tests {
    use phux_client::tree::DocumentKey;

    use super::super::super::surface_wayland::Op;
    use super::*;

    #[test]
    fn inputs_name_what_they_would_send() {
        assert_eq!(
            input_label(&DocumentInput::Click { x: 40, y: 12 }),
            "click at 40,12"
        );
        assert_eq!(
            input_label(&DocumentInput::Type {
                text: "hi\nthere".to_owned()
            }),
            r"type 'hi\nthere'"
        );
        assert_eq!(
            input_label(&DocumentInput::Key {
                key: DocumentKey::Enter
            }),
            "press the Enter key"
        );
        assert_eq!(
            input_label(&DocumentInput::Drag {
                from: (1, 2),
                to: (30, 40)
            }),
            "drag from 1,2 to 30,40"
        );
        assert_eq!(
            input_label(&DocumentInput::Paste {
                text: "x".to_owned(),
                chord: true
            }),
            "paste 'x', then press the paste chord"
        );
    }

    #[test]
    fn native_key_steps_list_their_codes() {
        let op = Op::Keys {
            keymap: String::new(),
            codes: vec![9, 10],
            mods: 4,
            held: vec![37],
        };
        assert_eq!(
            op_label(&op),
            "press key codes 9, 10 holding key codes 37 with modifier mask 0x4"
        );
        let plain = Op::Keys {
            keymap: String::new(),
            codes: vec![9],
            mods: 0,
            held: Vec::new(),
        };
        assert_eq!(op_label(&plain), "press key codes 9");
    }
}
