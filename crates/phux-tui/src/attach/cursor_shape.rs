//! The shape that the outer terminal's cursor had before the attach.
use std::io::{self, Write};

use phux_client::attach::input::StdinParser;

/// DECRQSS for DECSCUSR. A terminal without it swallows the string.
const ASK_SHAPE: &[u8] = b"\x1bP$q q\x1b\\";

/// Whether to ask. GNU screen passes the inside of the string on to its own
/// terminal, which prints it, and old Linux consoles print it too.
fn can_ask(var: impl Fn(&str) -> Option<String>) -> bool {
    var("STY").is_none_or(|session| session.is_empty())
        && var("TERM").is_none_or(|term| term != "linux")
}

/// Ask for the shape. The answer comes on stdin, in its own time.
pub(in crate::attach) fn ask_cursor_shape(out: &mut impl Write) -> io::Result<()> {
    if can_ask(|key| std::env::var(key).ok()) {
        out.write_all(ASK_SHAPE)?;
        crate::attach::terminal_probe::note_asked();
    }
    Ok(())
}

/// Keep the shape if `parser` has just heard it.
pub(in crate::attach) fn hear_cursor_shape(parser: &mut StdinParser) {
    if let Some(shape) = parser.take_cursor_shape() {
        phux_crash::terminal::set_cursor_shape(shape);
    }
}

/// Give the cursor back the shape it had, or the terminal's default.
pub(in crate::attach) fn write_cursor_shape(out: &mut impl Write) -> io::Result<()> {
    write!(out, "\x1b[{} q", phux_crash::terminal::cursor_shape())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_that_would_print_the_question_is_not_asked() {
        let with = |name: &'static str, value: &'static str| {
            can_ask(move |key| (key == name).then(|| value.to_owned()))
        };
        assert!(with("TERM", "xterm-256color"));
        assert!(with("STY", ""));
        assert!(!with("STY", "1234.pts-0.host"));
        assert!(!with("TERM", "linux"));
    }
}
