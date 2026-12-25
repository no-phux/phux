use super::{CellWide, Pen, Style, write_reset_and_sgr_unresolved};
use std::io::Write as _;

/// The empty cells since the last glyph of a row, not written yet.
///
/// An empty cell written as a space is text to the replica. At the next
/// resize it wraps a row of nothing onto a second row and pushes real lines
/// off the screen. So empty cells become spaces only when a glyph follows
/// them or their row wraps at the edge; at the end of a row they are erased.
#[derive(Default)]
pub(super) struct Blanks {
    /// Cells in a row that share a style, left to right.
    runs: Vec<(Style, usize)>,
    /// The row above left its edge free for a wide glyph that starts this row.
    edge_free: bool,
}

/// How a row ends.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum RowEnd {
    /// It soft-wraps, so it must be written up to its edge.
    Wraps,
    /// It soft-wraps a column early, as a wide glyph did not fit there. The
    /// replica leaves that column out by itself when the glyph is printed.
    WrapsEarly,
    /// The next row does not belong to it.
    #[default]
    Stops,
}

impl RowEnd {
    /// How a row ends that has the soft-wrap bit `wrapped`, and `last` in its
    /// last column.
    pub(super) const fn of(wrapped: bool, last: CellWide) -> Self {
        match (wrapped, last) {
            (false, _) => Self::Stops,
            (true, CellWide::SpacerHead) => Self::WrapsEarly,
            (true, _) => Self::Wraps,
        }
    }
}

impl Blanks {
    /// Start a row below one that ended as `above`.
    pub(super) fn begin_row(&mut self, above: RowEnd) {
        self.edge_free = above == RowEnd::WrapsEarly;
    }

    /// Take one more empty cell.
    pub(super) fn add(&mut self, style: Style, out: &mut Vec<u8>) {
        self.fill_edge(out);
        match self.runs.last_mut() {
            Some((last, run)) if *last == style => *run += 1,
            _ => self.runs.push((style, 1)),
        }
    }

    /// A glyph follows: write what is held back before it.
    pub(super) fn before_glyph(
        &mut self,
        wide: CellWide,
        out: &mut Vec<u8>,
        pen: &mut Option<Pen>,
    ) {
        if wide != CellWide::Wide {
            self.fill_edge(out);
        }
        self.edge_free = false;
        self.write(out, pen);
    }

    /// Finish a row. `above` is how the row above ended. Only printing marks
    /// its wrap, so an empty row below a wrap prints a space and erases it.
    pub(super) fn end_row(
        &mut self,
        (above, end): (RowEnd, RowEnd),
        cols: u16,
        out: &mut Vec<u8>,
        pen: &mut Option<Pen>,
    ) {
        // Erasing leaves nothing but a background.
        if end != RowEnd::Stops || !self.runs.iter().all(|(style, _)| only_background(style)) {
            self.write(out, pen);
            return;
        }
        let empty = self.runs.iter().map(|(_, run)| run).sum::<usize>() == usize::from(cols);
        if above != RowEnd::Stops && empty {
            out.extend_from_slice(b" \r");
        }
        // Each run erases to the edge, and the next one from its own start.
        let mut columns = 0;
        for (style, run) in self.runs.drain(..) {
            if columns > 0 {
                let _ = write!(out, "\x1b[{columns}C");
            }
            set_pen(style, out, pen);
            out.extend_from_slice(b"\x1b[K");
            columns = run;
        }
    }

    /// No wide glyph starts this row after all, so the wrap needs the edge.
    fn fill_edge(&mut self, out: &mut Vec<u8>) {
        if self.edge_free {
            out.push(b' ');
            self.edge_free = false;
        }
    }

    fn write(&mut self, out: &mut Vec<u8>, pen: &mut Option<Pen>) {
        for (style, run) in self.runs.drain(..) {
            set_pen(style, out, pen);
            out.resize(out.len() + run, b' ');
        }
    }
}

fn only_background(style: &Style) -> bool {
    let background = Style {
        bg_color: style.bg_color,
        ..Style::default()
    };
    *style == background
}

fn set_pen(style: Style, out: &mut Vec<u8>, pen: &mut Option<Pen>) {
    let wanted = (style, None, None);
    if pen.as_ref() != Some(&wanted) {
        write_reset_and_sgr_unresolved(out, &style);
        *pen = Some(wanted);
    }
}
