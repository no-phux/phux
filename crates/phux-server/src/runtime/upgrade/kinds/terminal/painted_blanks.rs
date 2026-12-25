//! Mends a replay from an image that wrote each empty cell as a space.
//!
//! Such spaces count as text, so the first resize after the upgrade wraps rows
//! of nothing and pushes real lines off the screen. The old image is the one
//! that writes the blob, so only the reader can mend it.

/// `replay` without the unstyled spaces at the end of its rows. A row that
/// soft-wraps runs on into the next one's bytes and keeps its spaces. Spaces
/// that a program wrote at the end of a row look the same and go too.
pub(super) fn drop_painted_blanks(replay: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(replay.len());
    let mut rest = replay;
    let mut plain = true;
    while let Some(&first) = rest.first() {
        let len = match first {
            0x1b => escape_len(rest),
            b' ' => rest.iter().take_while(|&&byte| byte == b' ').count(),
            _ => 1,
        };
        let (token, after) = rest.split_at(len);
        if first == 0x1b && token.ends_with(b"m") {
            plain = token == PEN_RESET;
        }
        if first != b' ' || !plain || !row_ends(after) {
            out.extend_from_slice(token);
        }
        rest = after;
    }
    out
}

const PEN_RESET: &[u8] = b"\x1b[0m";

/// Length of the escape sequence that `bytes` starts with: a `CSI`, or a
/// string (`OSC`, `APC`) up to its terminator, so its text is left alone.
fn escape_len(bytes: &[u8]) -> usize {
    let body = bytes.get(2..).unwrap_or_default();
    let end = match bytes.get(1) {
        Some(b'[') => (body.iter()).position(|byte| (0x40..=0x7e).contains(byte)),
        Some(b']' | b'_') => (body.windows(2))
            .position(|pair| pair == b"\x1b\\")
            .map(|at| at + 1),
        _ => return bytes.len().min(2),
    };
    end.map_or(bytes.len(), |at| at + 3)
}

/// Whether a row is over at `after`: a new line, a cursor move, the scroll
/// that ends the history, or the images that follow the last row.
fn row_ends(after: &[u8]) -> bool {
    if after.starts_with(b"\r\n") || after.starts_with(b"\x1b_G") {
        return true;
    }
    let after = after.strip_prefix(PEN_RESET).unwrap_or(after);
    after.starts_with(b"\x1b[") && matches!(after[escape_len(after) - 1], b'H' | b'S')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_spaces_at_the_end_of_a_row_go_and_all_others_stay() {
        for (written, mended) in [
            (
                "\x1b[1;1H\x1b[0ma b   \x1b[2;1H    ",
                "\x1b[1;1H\x1b[0ma b\x1b[2;1H    ",
            ),
            // The last row, before the cursor is placed.
            (
                "ab   \x1b[0m\x1b[1;3H\x1b[?25h",
                "ab\x1b[0m\x1b[1;3H\x1b[?25h",
            ),
            // History rows, and the scroll after them.
            ("ab  \r\n   \x1b[0m\x1b[2S", "ab\r\n\x1b[0m\x1b[2S"),
            // The row wraps: the next one follows without a cursor move.
            ("ab  cd  \x1b[3;1H", "ab  cd\x1b[3;1H"),
            // A change of pen inside a row.
            (
                "ab  \x1b[0m\x1b[1mcd\x1b[3;1H",
                "ab  \x1b[0m\x1b[1mcd\x1b[3;1H",
            ),
            // A colored background reaches the edge.
            (
                "a\x1b[0m\x1b[44m   \x1b[2;1H",
                "a\x1b[0m\x1b[44m   \x1b[2;1H",
            ),
            ("\x1b[44m \x1b[0m   \x1b[2;1H", "\x1b[44m \x1b[0m\x1b[2;1H"),
            // The text of a title is no row.
            ("\x1b]2;a  \r\nb\x1b\\", "\x1b]2;a  \r\nb\x1b\\"),
            ("ab  \x1b_Ga=d;  \x1b\\", "ab\x1b_Ga=d;  \x1b\\"),
            ("cut \x1b[", "cut \x1b["),
        ] {
            let got = drop_painted_blanks(written.as_bytes());
            assert_eq!(String::from_utf8_lossy(&got), mended, "{written:?}");
        }
    }
}
