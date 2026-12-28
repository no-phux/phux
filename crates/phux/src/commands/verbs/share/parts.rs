//! A part of a file, by bytes or by lines.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::super::{EXIT_USAGE, Refusal, codes};

/// The most bytes that JSON has when nobody says how many.
const MOST_IN_JSON: u64 = 64 * 1024;
const MOST_LINES: u64 = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    /// From this byte on, and how many.
    Bytes(u64, u64),
    /// From this line on, from 1, and how many.
    Lines(u64, u64),
}

fn index(at: u64, bytes: &[u8]) -> usize {
    usize::try_from(at).map_or(bytes.len(), |at| at.min(bytes.len()))
}

/// Where the line after the first `count` ones begins.
fn after(bytes: &[u8], count: u64) -> usize {
    let Some(last) = count.checked_sub(1) else {
        return 0;
    };
    let mut ends = (0..bytes.len()).filter(|at| bytes[*at] == b'\n');
    let end = usize::try_from(last).ok().and_then(|last| ends.nth(last));
    end.map_or(bytes.len(), |end| end + 1)
}

impl Part {
    pub(super) fn of(
        bytes: (Option<u64>, Option<u64>),
        lines: (Option<u64>, Option<u64>),
        is_json: bool,
    ) -> Self {
        if lines != (None, None) {
            let from = lines.0.unwrap_or(1).max(1);
            return Self::Lines(from, lines.1.unwrap_or(MOST_LINES));
        }
        let most = if is_json { MOST_IN_JSON } else { u64::MAX };
        Self::Bytes(bytes.0.unwrap_or(0), bytes.1.unwrap_or(most))
    }

    /// It, and where the next one begins when there is one.
    pub(super) fn cut(self, all: &[u8]) -> (&[u8], Option<u64>) {
        let (from, to) = match self {
            Self::Bytes(from, most) => (index(from, all), index(from.saturating_add(most), all)),
            Self::Lines(from, most) => {
                let before = from - 1;
                (after(all, before), after(all, before.saturating_add(most)))
            }
        };
        let to = whole(all, from, to);
        let next = match self {
            Self::Bytes(..) => to as u64,
            Self::Lines(from, most) => from.saturating_add(most),
        };
        (&all[from..to], (to < all.len()).then_some(next))
    }

    /// Put it into `said`.
    pub(super) fn describe(self, all: &[u8], said: &mut Value) -> Result<(), Refusal> {
        let (part, next) = self.cut(all);
        let (at, name) = match self {
            Self::Bytes(from, _) => (("offset", from), "next_offset"),
            Self::Lines(from, _) => (("line", from), "next_line"),
        };
        match std::str::from_utf8(part) {
            Ok(text) => said["text"] = json!(text),
            Err(_) if matches!(self, Self::Lines(..)) => {
                let remedy = "ask for a part of it with `--offset` and `--max-bytes`";
                let why = "it is not text, so it has no lines";
                return Err(Refusal::new(codes::USAGE_ERROR, why, remedy, EXIT_USAGE));
            }
            Err(_) => said["data_base64"] = json!(STANDARD.encode(part)),
        }
        said[at.0] = json!(at.1);
        said["truncated"] = json!(next.is_some());
        if let Some(next) = next {
            said[name] = json!(next);
        }
        Ok(())
    }
}

/// `to`, or the start of the character that it is in the middle of. A part
/// always has something of what follows.
fn whole(all: &[u8], from: usize, to: usize) -> usize {
    let is_inside = |at: usize| all.get(at).is_some_and(|byte| byte & 0xC0 == 0x80);
    let near = (to.saturating_sub(3)..=to).rev();
    let start = near.into_iter().find(|at| !is_inside(*at));
    start.filter(|start| *start > from).unwrap_or(to)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever goes on where the last part ended has all of the file.
    #[test]
    fn parts_make_up_the_whole() {
        let text = "aä\n€uro\n\nlast".as_bytes();
        for most in 1..=text.len() as u64 {
            let (mut all, mut at) = (Vec::new(), Some(0));
            while let Some(from) = at {
                let (part, next) = Part::Bytes(from, most).cut(text);
                assert!(!part.is_empty());
                assert!(most < 3 || std::str::from_utf8(part).is_ok(), "{most}");
                all.extend_from_slice(part);
                at = next;
            }
            assert_eq!(all, text, "{most}");
        }
        let (mut all, mut at) = (Vec::new(), Some(1));
        while let Some(from) = at {
            let (part, next) = Part::Lines(from, 1).cut(text);
            all.push(part);
            at = next;
        }
        assert_eq!(all.concat(), text);
        assert_eq!(all.len(), 4);
    }

    #[test]
    fn a_part_past_the_end_is_empty() {
        assert_eq!(Part::Bytes(9, 9).cut(b"abc"), (&b""[..], None));
        assert_eq!(Part::Lines(9, 9).cut(b"abc"), (&b""[..], None));
        assert_eq!(
            Part::Lines(1, u64::MAX).cut(b"a\nb\n"),
            (&b"a\nb\n"[..], None)
        );
    }
}
