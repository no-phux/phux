//! Finding text in every line that a terminal keeps.

use std::collections::VecDeque;

use libghostty_vt::grid_ref::GridRef;
use libghostty_vt::point::{Coordinate, Point};
use libghostty_vt::screen::CellWide;
use libghostty_vt::{Error, Terminal};

use super::Letter;

/// Rolling window of scalars compared against the search needle.
struct NeedleScan<'needle> {
    needle: &'needle [char],
    max_matches: usize,
    window: VecDeque<(char, Letter)>,
    ranges: Vec<(Letter, Letter)>,
    case_sensitive: bool,
}

impl<'needle> NeedleScan<'needle> {
    fn new(needle: &'needle [char], max_matches: usize, case_sensitive: bool) -> Self {
        Self {
            needle,
            max_matches,
            window: VecDeque::with_capacity(needle.len()),
            ranges: Vec::new(),
            case_sensitive,
        }
    }

    /// Feed one scalar; reports whether every requested match has been collected.
    fn push(&mut self, scalar: char, point: Letter) -> bool {
        self.window.push_back((scalar, point));
        if self.window.len() > self.needle.len() {
            self.window.pop_front();
        }
        if self.window.len() == self.needle.len()
            && self
                .window
                .iter()
                .zip(self.needle)
                .all(|((value, _), expected)| self.scalar_matches(*value, *expected))
        {
            let (Some((_, start)), Some((_, end))) = (self.window.front(), self.window.back())
            else {
                unreachable!("a matched search window is non-empty");
            };
            self.ranges.push((*start, *end));
        }
        self.ranges.len() == self.max_matches
    }

    fn into_ranges(self) -> Vec<(Letter, Letter)> {
        self.ranges
    }

    const fn scalar_matches(&self, value: char, expected: char) -> bool {
        if self.case_sensitive {
            value == expected
        } else {
            value.eq_ignore_ascii_case(&expected)
        }
    }
}

/// Read one history row's soft-wrap flag, or `None` once history runs out.
fn history_row_wrapped_at(terminal: &Terminal<'_>, y: u32) -> Result<Option<bool>, Error> {
    let first = match terminal.grid_ref(Point::History(Coordinate { x: 0, y })) {
        Ok(value) => value,
        Err(Error::InvalidValue) => return Ok(None),
        Err(error) => return Err(error),
    };
    Ok(Some(first.row()?.is_wrapped()?))
}

/// Feed every scalar of one history row to the scan; reports whether it filled.
fn scan_history_row(
    terminal: &Terminal<'_>,
    scan: &mut NeedleScan<'_>,
    cols: u16,
    y: u32,
    wrapped: bool,
) -> Result<bool, Error> {
    let mut blanks = Vec::new();
    for x in 0..cols {
        let grid_ref = terminal.grid_ref(Point::History(Coordinate { x, y }))?;
        let Some(scalars) = search_cell_graphemes(&grid_ref)? else {
            continue;
        };
        if scalars.is_empty() {
            blanks.push(x);
            continue;
        }
        // Textless interior cells are spaces, not adjacency. Delay them so
        // trailing empty padding does not separate text from its newline.
        if scan_blank_columns(scan, &mut blanks, y) {
            return Ok(true);
        }
        for scalar in scalars {
            if scan.push(scalar, (x, y)) {
                return Ok(true);
            }
        }
    }
    // A soft wrap continues the same logical line, including sparse gaps
    // before a wide spacer head. Only hard-line padding is discarded.
    Ok(wrapped && scan_blank_columns(scan, &mut blanks, y))
}

fn scan_blank_columns(scan: &mut NeedleScan<'_>, blanks: &mut Vec<u16>, y: u32) -> bool {
    for blank in blanks.drain(..) {
        if scan.push(' ', (blank, y)) {
            return true;
        }
    }
    false
}

/// Wide continuation cells occupy columns but contribute no searchable text.
fn search_cell_graphemes(grid_ref: &GridRef<'_>) -> Result<Option<Vec<char>>, Error> {
    if matches!(
        grid_ref.cell()?.wide()?,
        CellWide::SpacerTail | CellWide::SpacerHead
    ) {
        return Ok(None);
    }
    grid_ref_graphemes(grid_ref).map(Some)
}

/// Scan loaded history oldest-first for `needle`, stopping at `max_matches` ranges.
///
/// A row that is not soft-wrapped ends a logical line, so a newline scalar is fed
/// at its end; the needle therefore matches across the engine's own row wrapping.
///
/// # Errors
///
/// [`Error`] when the terminal can't be read.
pub(super) fn scan_history_for_needle(
    terminal: &Terminal<'_>,
    needle: &str,
    max_matches: usize,
    case_sensitive: bool,
) -> Result<Vec<(Letter, Letter)>, Error> {
    let needle: Vec<char> = needle.chars().collect();
    let mut scan = NeedleScan::new(&needle, max_matches, case_sensitive);
    let cols = terminal.cols()?;
    let mut y = 0_u32;
    while let Some(wrapped) = history_row_wrapped_at(terminal, y)? {
        if scan_history_row(terminal, &mut scan, cols, y, wrapped)? {
            break;
        }
        if !wrapped && scan.push('\n', (cols.saturating_sub(1), y)) {
            break;
        }
        let Some(next) = y.checked_add(1) else {
            break;
        };
        y = next;
    }
    Ok(scan.into_ranges())
}

fn grid_ref_graphemes(grid_ref: &GridRef<'_>) -> Result<Vec<char>, Error> {
    let mut inline = ['\0'; 8];
    match grid_ref.graphemes(&mut inline) {
        Ok(len) => Ok(inline[..len].to_vec()),
        Err(Error::OutOfSpace { required }) => {
            let mut values = vec!['\0'; required];
            let len = grid_ref.graphemes(&mut values)?;
            values.truncate(len);
            Ok(values)
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_cells_count_at_soft_wraps_but_not_as_padding_of_hard_lines() -> Result<(), Error> {
        let mut terminal = Terminal::new(4, 4)?;
        terminal.vt_write("a\x1b[2C界x".as_bytes());
        assert!(scan_history_for_needle(&terminal, "a界x", 1, true)?.is_empty());
        assert_eq!(
            scan_history_for_needle(&terminal, "a  界x", 1, true)?,
            [((0, 0), (2, 1))]
        );

        let mut terminal = Terminal::new(4, 4)?;
        terminal.vt_write(b"ab\r\ncd");
        assert_eq!(
            scan_history_for_needle(&terminal, "ab\ncd", 1, true)?,
            [((0, 0), (1, 1))]
        );
        Ok(())
    }
}
