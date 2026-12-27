//! What a screen reader gets from a terminal grid, and only while one reads.
//!
//! Flattening the screen into a string costs a walk over every cell on each
//! frame, so the grid builds its words only while assistive technology reads
//! the window (`Tx::assistive_technology`, or the phone host's report). Off,
//! the grid is a named `terminal` with no value, and costs nothing more.
//!
//! A phone's readers move by element, so the screen is the terminal's value.
//! It is named by the pane's card (`ui::panes::name`): its title and state.

use phux_client_runtime::publication::GridFrame;
use phux_protocol::ids::ResourceId;
use rune::El;

use crate::perf;

/// How the grid speaks to a screen reader.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Reader {
    /// No reader: a named terminal with no value.
    #[default]
    Off,
    /// The screen as the terminal's value.
    Value,
}

impl Reader {
    /// The mode for a window: `reading` when assistive technology reads it.
    pub(crate) const fn of(reading: bool) -> Self {
        if reading { Self::Value } else { Self::Off }
    }
}

/// The key of the element whose label names `terminal`: its pane's card
/// (`ui::panes::name`), so a title change renames the terminal without
/// rebuilding its grid.
fn named_by(terminal: &ResourceId) -> String {
    crate::ui::element_keys::pane_card(terminal)
}

/// `grid` with its screen-reader semantics for `reader`: a named, read-only
/// terminal, with the screen as its value while one reads.
pub(super) fn dress(grid: El, frame: &GridFrame, reader: Reader) -> El {
    // The glyph runs under it are drawing, not words (`row_el`).
    let terminal = grid
        .role("terminal")
        .labelled_by(named_by(&frame.terminal_id))
        .read_only(true);
    match reader {
        Reader::Value => terminal.a11y_value(value(frame)),
        Reader::Off => terminal,
    }
}

/// The screen's words as a terminal's value: every row, trailing blank
/// rows trimmed. Counted.
fn value(frame: &GridFrame) -> String {
    perf::READER_TEXT.incr();
    #[cfg(test)]
    BUILT.with(|built| built.set(built.get() + 1));
    frame.text()
}

#[cfg(test)]
thread_local! {
    /// Screens this thread flattened for a reader; the perf counter is
    /// process-wide and every test shares it.
    pub(super) static BUILT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests;
