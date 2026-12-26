//! The end of the output that means nothing by itself yet: a sequence or a
//! character that a write cut in two.
//!
//! No picture has it, so whoever goes on from a picture needs it as well, or
//! prints the rest of a sequence as text.

const ESC: u8 = 0x1b;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;
const BEL: u8 = 0x07;

/// Most of it that is kept. The rest of a longer string is lost, and what
/// ends it is not.
const MOST: usize = 4 * 1024 * 1024;

/// Bytes of room that stay for the next one, so that ordinary output takes no
/// memory anew.
const ROOM: usize = 1024;

/// See the [module](self).
#[derive(Debug, Default)]
pub(super) struct Unfinished(Vec<u8>);

impl Unfinished {
    pub(super) fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// The program wrote this. An `ESC` begins anew whatever came before it,
    /// so only what follows the last one can be open.
    pub(super) fn wrote(&mut self, bytes: &[u8]) {
        let known = match memchr::memrchr(ESC, bytes) {
            Some(at) => {
                self.0.clear();
                self.0.extend_from_slice(&bytes[at..]);
                0
            }
            None if self.0.first() == Some(&ESC) => {
                let known = self.0.len();
                let room = MOST.saturating_sub(known).min(bytes.len());
                self.0.extend_from_slice(&bytes[..room]);
                // What ends it may come after what there is room for.
                if room < bytes.len() && ends(&self.0, bytes) {
                    self.0.clear();
                }
                known
            }
            None => {
                self.0.extend_from_slice(last(bytes));
                let open = cut_character(&self.0).len();
                self.0.drain(..self.0.len() - open);
                return;
            }
        };
        if is_over(&self.0, known) {
            self.0.clear();
            self.0.shrink_to(ROOM);
            self.0.extend_from_slice(cut_character(last(bytes)));
        }
    }
}

/// The most of `bytes` that one character can have.
fn last(bytes: &[u8]) -> &[u8] {
    &bytes[bytes.len().saturating_sub(4)..]
}

/// Whether the sequence is over, when the first `known` bytes don't end it.
fn is_over(sequence: &[u8], known: usize) -> bool {
    let Some(kind) = sequence.get(1) else {
        return false;
    };
    let from = match kind {
        b'[' | b']' | b'P' | b'X' | b'^' | b'_' => known.max(2),
        _ => known.max(1),
    };
    ends(sequence, &sequence[from..])
}

/// Whether one of `more` ends the open `sequence`.
fn ends(sequence: &[u8], more: &[u8]) -> bool {
    let is_end = |byte: u8| match sequence.get(1) {
        Some(b'[') => matches!(byte, 0x40..=0x7e),
        Some(b']') => byte == BEL,
        // `ESC` ends these, or gives them up, and begins what comes next.
        Some(b'P' | b'X' | b'^' | b'_') => false,
        _ => matches!(byte, 0x30..=0x7e),
    };
    more.iter()
        .any(|&byte| matches!(byte, CAN | SUB) || is_end(byte))
}

/// The character at the end that has not all of its bytes yet.
fn cut_character(bytes: &[u8]) -> &[u8] {
    let tail = &bytes[bytes.len().saturating_sub(3)..];
    let Some(at) = tail.iter().rposition(|byte| *byte >= 0xc2) else {
        return &[];
    };
    let whole = match tail[at] {
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => 0,
    };
    let open = &tail[at..];
    let is_open = open.len() < whole && open[1..].iter().all(|byte| matches!(byte, 0x80..=0xbf));
    if is_open { open } else { &[] }
}

#[cfg(test)]
mod tests {
    use super::Unfinished;

    #[test]
    fn a_long_one_does_not_keep_its_room() {
        let mut open = Unfinished::default();
        open.wrote(b"\x1b_G");
        open.wrote(&b"A".repeat(1024 * 1024));
        open.wrote(b"\x1b\\");
        assert!(open.bytes().is_empty());
        assert!(open.0.capacity() < 1024 * 1024);
    }

    /// Written whole and cut at every byte, what is open is the same.
    fn open_after(text: &str) -> Vec<u8> {
        let bytes = text.as_bytes();
        let mut whole = Unfinished::default();
        whole.wrote(bytes);
        for at in 0..=bytes.len() {
            let mut cut = Unfinished::default();
            cut.wrote(&bytes[..at]);
            cut.wrote(&bytes[at..]);
            assert_eq!(cut.bytes(), whole.bytes(), "{text:?} cut at {at}");
        }
        whole.0
    }

    #[test]
    fn what_is_whole_leaves_nothing() {
        let all = [
            "",
            "plain \u{e9} \u{20ac} \u{1f600}",
            "\x1b[1;31mred",
            "\x1b]0;title\x07",
            "\x1b]8;;http://x\x1b\\",
            "\x1bPq#0~\x1b\\",
            "\x1b_Ga=T;AAAA\x1b\\",
            "\x1b(B",
            "\x1b7",
            "\x1b[12\x18",
            "\x1b]0;given up\x1a",
        ];
        for text in all {
            assert!(open_after(text).is_empty(), "{text:?}");
        }
    }

    #[test]
    fn what_is_open_is_kept_from_its_beginning() {
        let all = [
            ("a\x1b", "\x1b"),
            ("a\x1b[1;3", "\x1b[1;3"),
            ("\x1b[1m\x1b]0;tit", "\x1b]0;tit"),
            ("\x1b_Ga=T;AAAA\x07b", "\x1b_Ga=T;AAAA\x07b"),
            // The string is over, and only its last byte is to come.
            ("\x1b]0;title\x1b", "\x1b"),
            ("\x1b(", "\x1b("),
        ];
        for (text, open) in all {
            assert_eq!(open_after(text), open.as_bytes(), "{text:?}");
        }
    }

    #[test]
    fn a_character_that_was_cut_is_kept() {
        for sign in ["\u{e9}", "\u{20ac}", "\u{1f600}"] {
            for at in 1..sign.len() {
                let mut open = Unfinished::default();
                open.wrote(b"\x1b[0mx");
                open.wrote(&sign.as_bytes()[..at]);
                assert_eq!(open.bytes(), &sign.as_bytes()[..at]);
                open.wrote(&sign.as_bytes()[at..]);
                assert!(open.bytes().is_empty());
            }
        }
    }
}
