//! Rows as text, a block at a time, for a search through all of them.

use phux_terminal_api::actor::TextBlock;

use libghostty_vt::grid_ref::TrackedGridRef;
use libghostty_vt::point::Space;
use libghostty_vt::screen::Screen;

use super::projection::plain_rows;
use super::{GhosttyTerminal, Point, PointCoordinate, SynthesisError};

/// Rows read in one turn of the actor, which holds up its input that long.
const ROWS: u32 = 512;
/// Rows a block may grow by so that it does not begin inside a line. A longer
/// line is read in parts.
const WRAPPED: u32 = 256;

/// Numbers the last row of a terminal, so that a number tells later how many
/// rows came after it. The rows a terminal holds do not: a full history loses
/// one for each that is printed.
#[derive(Debug, Default)]
pub struct RowCount {
    pin: Option<Pin>,
    number: u32,
}

/// On the cursor's row when the last one was numbered. It moves with that row.
/// Blank rows below the cursor go when the window gets smaller, but not one
/// that is pinned: text would leave the view in its place.
#[derive(Debug)]
struct Pin {
    on: TrackedGridRef<'static>,
    screen: Screen,
    /// Rows from it to the last one.
    below: u32,
}

impl RowCount {
    /// The number of the last row now. When the row numbered before is gone,
    /// so is every older one, and all rows count as new.
    fn last(
        &mut self,
        terminal: &GhosttyTerminal<'static>,
        rows: u32,
    ) -> Result<u32, SynthesisError> {
        let screen = terminal.active_screen()?;
        let y = rows.saturating_sub(1);
        let was = self.pin.as_ref().filter(|pin| pin.screen == screen);
        let was = was.and_then(|pin| {
            let on = pin.on.point(Space::Screen).ok()??;
            Some((on.y.saturating_add(pin.below), pin.below))
        });
        // Fewer than before when blank rows at the end went.
        let new = was.map_or(rows, |(was, _)| y.wrapping_sub(was));
        self.number = self.number.wrapping_add(new);

        let of_view = u32::from(terminal.rows()?);
        let below = of_view.saturating_sub(1 + u32::from(terminal.cursor_y()?));
        // A new pin packs the history again that the block before opened.
        if was != Some((y, below)) {
            let on = terminal.track_grid_ref(at(0, y.saturating_sub(below)))?;
            self.pin = Some(Pin { on, screen, below });
        }
        Ok(self.number)
    }
}

/// The block that ends `up` rows above the last one, or that ended there when
/// `count` gave the last row the number `then` (0: now). Empty past the oldest
/// row.
pub fn text_block(
    terminal: &GhosttyTerminal<'static>,
    count: &mut RowCount,
    up: u32,
    then: u32,
) -> Result<TextBlock, SynthesisError> {
    let rows = u32::try_from(terminal.total_rows()?).unwrap_or(u32::MAX);
    let last = count.last(terminal, rows)?;
    let printed = if then == 0 {
        0
    } else {
        last.wrapping_sub(then).cast_signed()
    };
    let up = up.saturating_add_signed(printed).min(rows);
    let end = rows - up;
    let mut block = TextBlock {
        up,
        last,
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
