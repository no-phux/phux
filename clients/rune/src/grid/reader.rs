//! What a screen reader gets from a terminal grid, and only while one reads.
//!
//! Flattening the screen into a string costs a walk over every cell on each
//! frame, so the grid builds its words only while assistive technology reads
//! the window (`Tx::assistive_technology`, or the phone host's report). Off,
//! the grid is a named `terminal` with no value, and costs nothing more.
//!
//! On a desktop the words are a read-only text area beneath the pane's
//! terminal, laid out on its cells one line per row in the grid's own mono
//! metrics, with its caret at the terminal cursor: `VoiceOver` reads by
//! line, word and character from where the shell's prompt is, as
//! Terminal.app offers, and says it is a terminal. It never takes the
//! keyboard (typing stays the terminal's) and draws nothing; the terminal
//! is drawn over it, so the pointer's presses and drags stay the
//! terminal's. A phone, whose readers move by element, gets the screen as
//! the terminal's value.
//!
//! Either way the words are named by the pane's card (`ui::panes::name`):
//! its title, state and place in the split.

use phux_client_runtime::publication::GridFrame;
use phux_protocol::ids::ResourceId;
use rune::{Color, El, TextEdit, el, memo, text_input};

use super::Metrics;
use crate::perf;

/// How the grid speaks to a screen reader.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Reader {
    /// No reader: a named terminal with no value.
    #[default]
    Off,
    /// The screen as the terminal's value (a phone).
    Value,
    /// A read-only text area under the cells with its caret at the cursor
    /// (a desktop), in place of the terminal's own node.
    Caret,
}

impl Reader {
    /// The mode for a window: `reading` when assistive technology reads it,
    /// `phone` for the phone form.
    pub(crate) const fn of(reading: bool, phone: bool) -> Self {
        match (reading, phone) {
            (false, _) => Self::Off,
            (true, true) => Self::Value,
            (true, false) => Self::Caret,
        }
    }
}

/// The key of the element whose label names `terminal`: its pane's card
/// (`ui::panes::name`), so a title change renames the terminal without
/// rebuilding its grid.
fn named_by(terminal: &ResourceId) -> String {
    crate::ui::element_keys::pane_card(terminal)
}

/// `grid` with its screen-reader semantics for `reader`: a named, read-only
/// terminal, with the screen as its value on a phone. With a desktop's
/// text area ([`beneath`]) the grid is drawing alone.
pub(super) fn dress(grid: El, frame: &GridFrame, reader: Reader) -> El {
    if reader == Reader::Caret {
        return grid;
    }
    // The glyph runs under it are drawing, not words (`row_el`).
    let terminal = grid
        .role("terminal")
        .labelled_by(named_by(&frame.terminal_id))
        .read_only(true);
    match reader {
        Reader::Value => terminal.a11y_value(value(frame)),
        Reader::Off | Reader::Caret => terminal,
    }
}

/// `host`, a terminal pane's body whose grid starts `pad` points in, over
/// the text area a desktop reader navigates when `reader` asks for one.
pub(crate) fn beneath(
    host: El,
    frame: &GridFrame,
    metrics: &Metrics,
    reader: Reader,
    pad: f32,
) -> El {
    if reader != Reader::Caret {
        return host;
    }
    let version = (
        std::ptr::from_ref(frame) as usize,
        (frame.generation, frame.stream_id, frame.bootstrap_id),
        frame.last_seq,
        (metrics.font_size.to_bits(), metrics.cell_w.to_bits()),
    );
    let key = reader_key(&frame.terminal_id);
    let area = memo(key, version, || caret_area(frame, metrics)).absolute(pad, pad);
    el().w_full()
        .h_full()
        .min_h(0.0)
        .min_w(0.0)
        .child(area)
        .child(host)
}

/// The text area: transparent, never focused, and drawn under the
/// terminal. Rune makes any field a text area; it says it is a terminal.
fn caret_area(frame: &GridFrame, metrics: &Metrics) -> El {
    let Screen { text, caret } = screen(frame);
    let mut edit = TextEdit::new(text);
    edit.anchor = caret;
    edit.focus = caret;
    // A cell more than the grid, so a full row never wraps on a rounding.
    let width = f32::from(frame.cols.saturating_add(1)) * metrics.cell_w;
    text_input(&edit, metrics.style(false, false))
        .key(reader_key(&frame.terminal_id))
        .labelled_by(named_by(&frame.terminal_id))
        .role_description_static("terminal")
        .read_only(true)
        .focusable(false)
        .color(Color::TRANSPARENT)
        .size(width, f32::from(frame.rows) * metrics.cell_h)
}

/// The key of the text area a reader navigates for `terminal`.
pub(crate) fn reader_key(terminal: &ResourceId) -> String {
    format!("reader-{terminal}")
}

/// One flattening of the screen for a reader, counted.
fn counted() {
    perf::READER_TEXT.incr();
    #[cfg(test)]
    BUILT.with(|built| built.set(built.get() + 1));
}

/// The screen's words as a terminal's value: every row, trailing blank
/// rows trimmed.
fn value(frame: &GridFrame) -> String {
    counted();
    frame.text()
}

/// The screen's words and the cursor's byte in them.
pub(super) struct Screen {
    pub(super) text: String,
    pub(super) caret: usize,
}

/// Every row's text joined by newlines, trailing blank rows after the
/// cursor's dropped, the cursor's row padded out to its column so the caret
/// lands on the cell it is drawn in.
pub(super) fn screen(frame: &GridFrame) -> Screen {
    counted();
    let cursor = frame.cursor;
    let mut rows: Vec<String> = (0..frame.rows).map(|row| frame.row_text(row)).collect();
    let keep = rows
        .iter()
        .rposition(|row| !row.is_empty())
        .map_or(0, |last| last + 1)
        .max(usize::from(cursor.row) + 1)
        .min(rows.len());
    rows.truncate(keep);
    let mut caret = 0;
    for (at, row) in rows.iter_mut().enumerate() {
        if at == usize::from(cursor.row) {
            caret += column_byte(row, cursor.col);
            break;
        }
        caret += row.len() + 1;
    }
    let text = rows.join("\n");
    let caret = caret.min(text.len());
    Screen { text, caret }
}

/// The byte where `col` starts in `row`, padding `row` with spaces when the
/// column is past its trimmed end. Counts characters, as a cursor on a wide
/// character's second cell is rare and lands on its first.
fn column_byte(row: &mut String, col: u16) -> usize {
    let col = usize::from(col);
    let chars = row.chars().count();
    if col >= chars {
        row.extend(std::iter::repeat_n(' ', col - chars));
        return row.len();
    }
    row.char_indices().nth(col).map_or(row.len(), |(at, _)| at)
}

/// Screens this thread flattened for a reader.
#[cfg(test)]
pub(crate) fn builds() -> u64 {
    BUILT.with(std::cell::Cell::get)
}

#[cfg(test)]
thread_local! {
    /// Screens this thread flattened for a reader; the perf counter is
    /// process-wide and every test shares it.
    pub(super) static BUILT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests;
