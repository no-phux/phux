//! Mends a replay from an image that wrote each empty cell as a space.
//!
//! Such spaces count as text, so the first resize after the upgrade wraps rows
//! of nothing and pushes real lines off the screen. The old image is the one
//! that writes the blob, so only the reader can mend it.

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
