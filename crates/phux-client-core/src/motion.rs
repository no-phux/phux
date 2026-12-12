//! Vi cursor motions within one terminal row, shared by every client's
//! keyboard copy mode: the row's cells in, the target column out.

/// A cursor move within one row that depends on the row's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowMotion {
    /// `w`: the start of the next word.
    WordForward,
    /// `b`: the start of this word, or of the one before.
    WordBack,
    /// `e`: the end of this word, or of the next.
    WordEnd,
    /// `$`: the last cell with text.
    LineEnd,
    /// `^`: the first cell with text.
    FirstNonBlank,
}

/// Vi's three character classes: blank, word (`[A-Za-z0-9_]` and any other
/// alphanumeric), punctuation.
fn class(codepoint: u32) -> u8 {
    match char::from_u32(codepoint) {
        None | Some('\0') => 0,
        Some(c) if c.is_whitespace() => 0,
        Some(c) if c.is_alphanumeric() || c == '_' => 1,
        Some(_) => 2,
    }
}

/// The column `motion` lands on from `col` in a row whose cells hold
/// `cells` (one codepoint per cell, `0` for an empty cell).
// ponytail: motions stop at the row's ends rather than wrapping to the
// next or previous row as vi does; `j`/`k` cross rows. Wrap here if asked.
#[must_use]
pub fn row_motion_target(cells: &[u32], col: u16, motion: RowMotion) -> u16 {
    let classes: Vec<u8> = cells.iter().map(|&cell| class(cell)).collect();
    let n = classes.len();
    let at = usize::from(col).min(n.saturating_sub(1));
    let last_text = classes.iter().rposition(|&c| c != 0).unwrap_or(0);
    let target = match motion {
        RowMotion::LineEnd => last_text,
        RowMotion::FirstNonBlank => classes.iter().position(|&c| c != 0).unwrap_or(0),
        RowMotion::WordForward => {
            let mut i = at;
            while i < n && classes[i] == classes[at] {
                i += 1;
            }
            while i < n && classes[i] == 0 {
                i += 1;
            }
            if i < n { i } else { last_text.max(at) }
        }
        RowMotion::WordEnd => {
            let mut i = at + 1;
            while i < n && classes[i] == 0 {
                i += 1;
            }
            if i >= n {
                at
            } else {
                while i + 1 < n && classes[i + 1] == classes[i] {
                    i += 1;
                }
                i
            }
        }
        RowMotion::WordBack => {
            let mut i = at.saturating_sub(1);
            while i > 0 && classes.get(i) == Some(&0) {
                i -= 1;
            }
            while i > 0 && classes[i - 1] == classes[i] && classes[i] != 0 {
                i -= 1;
            }
            i
        }
    };
    u16::try_from(target).unwrap_or(u16::MAX)
}

/// The first and last column of the word (run of one character class) under
/// `col`: what a copy with nothing selected takes.
#[must_use]
pub fn word_span(cells: &[u32], col: u16) -> (u16, u16) {
    word_object(cells, col, false)
}

/// Vi's `iw` (`around` false) or `aw` at `col`: the word under it, and for
/// `aw` the blanks after it (or before it, when none lead to more text).
#[must_use]
pub fn word_object(cells: &[u32], col: u16, around: bool) -> (u16, u16) {
    let classes: Vec<u8> = cells.iter().map(|&cell| class(cell)).collect();
    if usize::from(col) >= classes.len() {
        return (col, col);
    }
    let (start, end) = object(&classes, usize::from(col), around);
    (
        u16::try_from(start).unwrap_or(col),
        u16::try_from(end).unwrap_or(col),
    )
}

/// Vi's `ip` (`around` false) or `ap` at `row`: the run of non-blank rows
/// (or of blank ones) holding it, and for `ap` the blank rows after it.
#[must_use]
pub fn paragraph_object(rows: &[Vec<u32>], row: usize, around: bool) -> (usize, usize) {
    let classes: Vec<u8> = rows
        .iter()
        .map(|cells| u8::from(cells.iter().any(|&cell| class(cell) != 0)))
        .collect();
    if row >= classes.len() {
        return (row, row);
    }
    object(&classes, row, around)
}

/// The run of one class holding `at`; `around` adds the blank (class 0) run
/// after it, or before it when the one after only reaches the edge. On a
/// blank run, `around` adds the run after it instead.
fn object(classes: &[u8], at: usize, around: bool) -> (usize, usize) {
    let n = classes.len();
    let run = |at: usize| {
        let same = |c: &&u8| **c == classes[at];
        (
            at - classes[..at].iter().rev().take_while(same).count(),
            at + classes[at + 1..].iter().take_while(same).count(),
        )
    };
    let (start, end) = run(at);
    if !around {
        return (start, end);
    }
    if classes[at] == 0 {
        return (start, if end + 1 < n { run(end + 1).1 } else { end });
    }
    let after = (end + 1 < n && classes[end + 1] == 0).then(|| run(end + 1).1);
    let before = (start > 0 && classes[start - 1] == 0).then(|| run(start - 1).0);
    match (after, before) {
        (Some(last), before) if last + 1 < n || before.is_none() => (start, last),
        (_, Some(first)) => (first, end),
        _ => (start, end),
    }
}

/// Vi's `%`: from the first bracket at or after `col` on `row`, the cell of
/// its partner among `rows`, nesting counted; `None` without either.
#[must_use]
pub fn matching_bracket(rows: &[Vec<u32>], row: usize, col: usize) -> Option<(usize, usize)> {
    const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
    let (col, forward, open, close) =
        rows.get(row)?
            .iter()
            .enumerate()
            .skip(col)
            .find_map(|(c, &cell)| {
                PAIRS.iter().find_map(|&(open, close)| {
                    let (open, close) = (u32::from(open), u32::from(close));
                    if cell == open {
                        Some((c, true, open, close))
                    } else if cell == close {
                        Some((c, false, close, open))
                    } else {
                        None
                    }
                })
            })?;
    let cells = rows
        .iter()
        .enumerate()
        .flat_map(|(r, cells)| cells.iter().enumerate().map(move |(c, &cell)| (r, c, cell)));
    let mut depth = 0_usize;
    let mut step = |(r, c, cell): (usize, usize, u32)| {
        if cell == open {
            depth += 1;
        } else if cell == close {
            depth -= 1;
            if depth == 0 {
                return Some((r, c));
            }
        }
        None
    };
    let flat: Vec<_> = cells.collect();
    let at = flat.iter().position(|&(r, c, _)| (r, c) == (row, col))?;
    if forward {
        flat[at..].iter().copied().find_map(&mut step)
    } else {
        flat[..=at].iter().rev().copied().find_map(&mut step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(row: &str) -> Vec<u32> {
        row.chars()
            .map(|c| if c == ' ' { 0 } else { u32::from(c) })
            .collect()
    }

    fn target(row: &str, col: u16, motion: RowMotion) -> u16 {
        row_motion_target(&cells(row), col, motion)
    }

    #[test]
    fn word_motions_follow_vi_word_classes_within_the_row() {
        //         0123456789012345678
        let row = "  foo bar.baz  qux ";
        assert_eq!(target(row, 0, RowMotion::FirstNonBlank), 2);
        assert_eq!(target(row, 0, RowMotion::LineEnd), 17);
        // w: next word start; punctuation is its own word.
        assert_eq!(target(row, 2, RowMotion::WordForward), 6);
        assert_eq!(target(row, 6, RowMotion::WordForward), 9);
        assert_eq!(target(row, 9, RowMotion::WordForward), 10);
        assert_eq!(target(row, 0, RowMotion::WordForward), 2);
        // The last word has nowhere to go but its own end.
        assert_eq!(target(row, 15, RowMotion::WordForward), 17);
        // e: end of this word, then of the next.
        assert_eq!(target(row, 2, RowMotion::WordEnd), 4);
        assert_eq!(target(row, 4, RowMotion::WordEnd), 8);
        assert_eq!(target(row, 17, RowMotion::WordEnd), 17);
        // b: start of this word, then of the one before.
        assert_eq!(target(row, 8, RowMotion::WordBack), 6);
        assert_eq!(target(row, 6, RowMotion::WordBack), 2);
        assert_eq!(target(row, 15, RowMotion::WordBack), 10);
        assert_eq!(target(row, 2, RowMotion::WordBack), 0);
        // A blank or empty row leaves the cursor at the left edge.
        assert_eq!(target("    ", 2, RowMotion::LineEnd), 0);
        assert_eq!(row_motion_target(&[], 3, RowMotion::WordForward), 0);
    }

    #[test]
    fn word_span_covers_the_run_under_the_cursor() {
        let row = cells("  foo bar.baz");
        assert_eq!(word_span(&row, 3), (2, 4));
        assert_eq!(word_span(&row, 9), (9, 9));
        assert_eq!(word_span(&row, 0), (0, 1));
        assert_eq!(word_span(&row, 40), (40, 40));
    }

    #[test]
    fn word_objects_take_the_word_and_for_aw_its_blanks() {
        //              0123456789012
        let row = cells("  foo bar.baz");
        assert_eq!(word_object(&row, 3, false), (2, 4));
        // aw: the blank after, or before when nothing follows the blanks.
        assert_eq!(word_object(&row, 3, true), (2, 5));
        assert_eq!(word_object(&row, 11, true), (10, 12));
        // On blanks, aw is the blanks and the word after.
        assert_eq!(word_object(&row, 0, true), (0, 4));
        let tail = cells("ab cd   ");
        assert_eq!(word_object(&tail, 3, true), (2, 4));
    }

    #[test]
    fn paragraph_objects_are_runs_of_non_blank_rows() {
        let rows: Vec<Vec<u32>> = ["one", "two", "", "   ", "three", ""]
            .iter()
            .map(|row| cells(row))
            .collect();
        assert_eq!(paragraph_object(&rows, 1, false), (0, 1));
        assert_eq!(paragraph_object(&rows, 0, true), (0, 3));
        assert_eq!(paragraph_object(&rows, 2, false), (2, 3));
        // The blank row after the last paragraph only reaches the edge, so ap
        // takes the blanks before it.
        assert_eq!(paragraph_object(&rows, 4, true), (2, 4));
    }

    #[test]
    fn matching_bracket_counts_nesting_across_rows() {
        let rows: Vec<Vec<u32>> = ["fn f(a) {", "  if (b[0]) {}", "}"]
            .iter()
            .map(|row| cells(row))
            .collect();
        // From before the bracket, the first one on the row is used.
        assert_eq!(matching_bracket(&rows, 0, 0), Some((0, 6)));
        assert_eq!(matching_bracket(&rows, 0, 8), Some((2, 0)));
        assert_eq!(matching_bracket(&rows, 2, 0), Some((0, 8)));
        assert_eq!(matching_bracket(&rows, 1, 5), Some((1, 10)));
        assert_eq!(matching_bracket(&rows, 1, 13), Some((1, 12)));
        assert_eq!(matching_bracket(&rows, 1, 14), None);
        assert_eq!(matching_bracket(&rows[..2], 0, 8), None);
    }
}
