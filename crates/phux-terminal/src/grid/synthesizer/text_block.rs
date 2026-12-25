//! Rows as text, a block at a time, for a search through all of them.

use phux_terminal_api::actor::TextBlock;

use super::projection::plain_rows;
use super::{GhosttyTerminal, Point, PointCoordinate, SynthesisError};

/// Rows read in one turn of the actor, which holds up its input that long.
const ROWS: u32 = 256;
/// Rows a block may grow by so that it does not begin inside a line. A longer
/// line is read in parts.
const WRAPPED: u32 = 256;

/// The block that ends `up` rows above the last one, or that ended there when
/// the terminal held `then` rows (0: now). Empty past the oldest row.
pub fn text_block(
    terminal: &GhosttyTerminal<'_>,
    up: u32,
    then: u32,
) -> Result<TextBlock, SynthesisError> {
    let rows = u32::try_from(terminal.total_rows()?).unwrap_or(u32::MAX);
    let printed = if then == 0 {
        0
    } else {
        rows.saturating_sub(then)
    };
    let up = up.saturating_add(printed).min(rows);
    let end = rows - up;
    let mut block = TextBlock {
        up,
        rows,
        ..TextBlock::default()
    };
    let cols = terminal.cols()?;
    if end == 0 || cols == 0 {
        return Ok(block);
    }
    let start = line_start(terminal, end.saturating_sub(ROWS))?;
    let text = plain_rows(terminal, at(0, start), at(cols - 1, end - 1))?;
    block.text.reserve(text.len() + 1);
    let mut lines = text.split('\n');
    for y in start..end {
        // Blank rows at the end are not in the text.
        let row = lines.next().unwrap_or_default();
        block
            .starts
            .push(u32::try_from(block.text.len()).unwrap_or(u32::MAX));
        // Every cell gives a byte at least, and a wide character leaves out
        // one cell of the last column, so a shorter row does not wrap.
        if row.len() + 1 >= usize::from(cols) && is_wrapped(terminal, y)? {
            block.text.push_str(row);
        } else {
            block.text.push_str(row.trim_end());
            block.text.push('\n');
        }
    }
    Ok(block)
}

/// The row where the line that `y` is part of begins, at most [`WRAPPED`] up.
fn line_start(terminal: &GhosttyTerminal<'_>, y: u32) -> Result<u32, SynthesisError> {
    let mut start = y;
    while start > 0 && y - start < WRAPPED && is_wrapped(terminal, start - 1)? {
        start -= 1;
    }
    Ok(start)
}

const fn at(x: u16, y: u32) -> Point {
    Point::Screen(PointCoordinate { x, y })
}

fn is_wrapped(terminal: &GhosttyTerminal<'_>, y: u32) -> Result<bool, SynthesisError> {
    Ok(terminal.grid_ref(at(0, y))?.row()?.is_wrapped()?)
}
