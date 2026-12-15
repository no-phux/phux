//! `UIKit` offsets are UTF-16 code units; Rune edits byte ranges. Reject a
//! split surrogate and validate an entire candidate before touching state.
use super::Action;
use rune::{Ime, TextEdit};

pub(super) fn byte(text: &str, offset: usize) -> Result<usize, String> {
    let mut utf16 = 0;
    for (at, c) in text.char_indices() {
        if utf16 == offset {
            return Ok(at);
        }
        utf16 += c.len_utf16();
    }
    if utf16 == offset {
        Ok(text.len())
    } else {
        Err("Native selection is not a UTF-16 character boundary.".into())
    }
}

pub(super) fn edit(edit: &mut TextEdit, action: Action) -> Result<(), String> {
    match action {
        Action::Replace {
            expected,
            text,
            anchor,
            focus,
        } => {
            if edit.text != expected {
                return Err("Native text context is stale.".into());
            }
            let (a, f) = (byte(&text, anchor)?, byte(&text, focus)?);
            let (normalized, a, f) = normalize_for_edit(edit, text, a, f);
            edit.undo_group(|edit| {
                edit.cancel_composition();
                if edit.text != normalized {
                    edit.set_selection(0, edit.text.len());
                    edit.paste(&normalized);
                }
                edit.set_selection(a, f);
            });
        }
        Action::Selection { anchor, focus } => {
            let (a, f) = (byte(&edit.text, anchor)?, byte(&edit.text, focus)?);
            edit.set_selection(a, f);
        }
        Action::Preedit {
            text,
            anchor,
            focus,
        } => {
            let (a, f) = (byte(&text, anchor)?, byte(&text, focus)?);
            edit.ime(&Ime::Preedit(text, Some((a, f)), Vec::new()));
        }
        Action::Cancel => {
            edit.ime(&Ime::Preedit(String::new(), None, Vec::new()));
        }
        Action::Paste { text } => {
            edit.paste(&text);
        }
        _ => return Err("This native operation does not address an editor.".into()),
    }
    Ok(())
}

/// Fast-path text normalization: ordinary typed characters (no `\r`, no NUL or
/// unusual control characters, and no `\n` in single-line fields) need no
/// `TextEdit` cloning at all. Anything else falls back to Rune's own paste
/// sanitizer on a minimal fresh probe without cloning undo history.
fn normalize_for_edit(
    edit: &TextEdit,
    text: String,
    orig_a: usize,
    orig_f: usize,
) -> (String, usize, usize) {
    let single_line = edit.is_single_line();
    let clean = text
        .bytes()
        .all(|b| (b >= 0x20 && b != 0x7f) || (!single_line && b == b'\n') || b == b'\t')
        && (!single_line || !text.contains(['\u{2028}', '\u{2029}']));
    if clean {
        return (text, orig_a, orig_f);
    }
    let normalized = sanitize(single_line, &text);
    let a = if orig_a == text.len() {
        normalized.len()
    } else {
        sanitize(single_line, &text[..orig_a]).len()
    };
    let f = if orig_f == orig_a {
        a
    } else if orig_f == text.len() {
        normalized.len()
    } else {
        sanitize(single_line, &text[..orig_f]).len()
    };
    (normalized, a, f)
}

fn sanitize(single_line: bool, text: &str) -> String {
    let mut probe = TextEdit::default();
    if single_line {
        probe.set_single_line(true);
    }
    probe.paste(text);
    std::mem::take(&mut probe.text)
}
