//! Text that a creator has whole, for a search to read a block at a time.

use phux_protocol::search::TextBlock;

use super::is_unseen;

/// Most bytes of a row. A longer line goes on in the next one.
const ROW: usize = 4 * 1024;
/// Most bytes of a block.
const BLOCK: usize = 64 * 1024;

/// The lines of a text, without what acts on a screen or can't be seen.
///
/// It answers what the method [`TEXT`](phux_protocol::v2::host::TEXT) is asked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rows {
    /// Every line ends in `\n`.
    text: String,
    starts: Vec<usize>,
}

impl Rows {
    /// The rows of `text`.
    #[must_use]
    pub fn new(text: &str) -> Self {
        let mut rows = Self::default();
        for line in text.lines() {
            rows.starts.push(rows.text.len());
            for c in line.chars() {
                if is_unseen(c) || (c.is_control() && c != '\t') {
                    continue;
                }
                let row = rows
                    .starts
                    .last()
                    .map_or(0, |start| rows.text.len() - start);
                if row + c.len_utf8() > ROW {
                    rows.starts.push(rows.text.len());
                }
                rows.text.push(c);
            }
            rows.text.push('\n');
        }
        rows
    }

    /// How many there are.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.starts.len()
    }

    /// Whether there is no text.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }

    /// Those that end `up` rows above the last one, and none above the first.
    /// A line is whole unless it is longer than a block.
    #[must_use]
    pub fn block(&self, up: u32) -> TextBlock {
        let small = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        let up_rows = usize::try_from(up).unwrap_or(usize::MAX);
        let end = self.len().saturating_sub(up_rows);
        let mut block = TextBlock {
            up,
            last: small(self.len()),
            ..TextBlock::default()
        };
        if end == 0 {
            return block;
        }
        let ends = self.starts.get(end).copied().unwrap_or(self.text.len());
        let first = self.starts[..end].partition_point(|start| ends - start > BLOCK);
        let begins_line = |row: &usize| {
            let start = self.starts[*row];
            start == 0 || self.text.as_bytes()[start - 1] == b'\n'
        };
        let first = (first..end).find(begins_line).unwrap_or(first);
        let from = self.starts[first];
        self.text[from..ends].clone_into(&mut block.text);
        let starts = self.starts[first..end].iter();
        block.starts = starts.map(|start| small(start - from)).collect();
        block
    }
}

#[cfg(test)]
mod tests {
    use super::{BLOCK, ROW, Rows};

    /// All blocks, the newest first, as a search asks for them.
    fn blocks(rows: &Rows) -> Vec<String> {
        let mut all = Vec::new();
        let mut up = 0;
        loop {
            let block = rows.block(up);
            assert_eq!(block.up, up);
            if block.starts.is_empty() {
                return all;
            }
            assert!(block.text.len() <= BLOCK);
            up += u32::try_from(block.starts.len()).unwrap_or(u32::MAX);
            all.push(block.text);
        }
    }

    #[test]
    fn a_search_reads_every_line_once_and_whole() {
        let text = "line one\nline two\n".repeat(15_000);
        let mut all = blocks(&Rows::new(&text));
        assert!(all.len() > 3 && all.iter().all(|block| block.starts_with("line ")));
        all.reverse();
        assert_eq!(all.concat(), text);
        assert_eq!(blocks(&Rows::new("")), [""; 0]);
    }

    #[test]
    fn a_line_is_as_many_rows_as_it_needs() {
        let long = "é".repeat(ROW);
        let rows = Rows::new(&format!("one\n{long}\nlast"));
        assert_eq!(rows.len(), 4);
        let block = rows.block(1);
        assert_eq!(block.text, format!("one\n{long}\n"));
        assert_eq!(block.starts, [0, 4, 4 + 4096]);
        let huge = "x".repeat(3 * BLOCK);
        let mut all = blocks(&Rows::new(&huge));
        all.reverse();
        assert_eq!(all.concat(), format!("{huge}\n"));
    }

    #[test]
    fn nothing_in_it_acts_on_a_screen() {
        let rows = Rows::new("a\u{1b}[31m\u{202e}b\r\n\tc\u{0}");
        assert_eq!(rows.block(0).text, "a[31mb\n\tc\n");
    }
}
