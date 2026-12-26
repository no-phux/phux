use super::{
    BoundedSnapshotBytes, CellWide, Extras, Format, GhosttyTerminal, GridRef, Point,
    PointCoordinate, Selection, SnapshotSynthesizer, SynthesisError, emit_screen_mode,
    history_window_start, kitty_replay, write_cup,
};
use std::{io::Write as _, sync::OnceLock};

impl<'alloc> SnapshotSynthesizer<'alloc> {
    /// History rows `[start, total)` as styled VT, then an SGR reset and an
    /// `SU` that scrolls them into the client's scrollback. Reads via
    /// `Point::History`, which never mutates the terminal.
    pub(super) fn scrollback_styled_bytes_bounded(
        terminal: &GhosttyTerminal<'alloc>,
        want: u32,
        viewport_rows: u16,
        max_bytes: usize,
    ) -> Result<Vec<u8>, SynthesisError> {
        let total = terminal.scrollback_rows()?;
        let start = history_window_start(total, want);
        if start == total {
            return Ok(Vec::new());
        }
        let mut out = BoundedSnapshotBytes::new(max_bytes);
        let last = paint_rows(terminal, Point::History, (0, start), total, &mut out)?;
        write_scrollback_scroll_off(&mut out, total - start, viewport_rows, last)?;
        Ok(out.into_inner())
    }
}

/// Write rows as styled VT, from column `x` of row `start` up to row `end`,
/// and say how the last one ends. Replayed from a blank cell on, it draws them:
/// CRLF joins the rows, printing on past the edge marks a soft wrap, and empty
/// cells are stepped over. As spaces they would be text to the replica, and a
/// resize would wrap them onto rows of their own.
pub(super) fn paint_rows(
    terminal: &GhosttyTerminal<'_>,
    space: fn(PointCoordinate) -> Point,
    (x, start): (u16, usize),
    end: usize,
    out: &mut BoundedSnapshotBytes,
) -> Result<RowEnd, SynthesisError> {
    let edge = terminal.cols()? - 1;
    let at = |x, y| {
        let y = u32::try_from(y).unwrap_or(u32::MAX);
        terminal.grid_ref(space(PointCoordinate { x, y }))
    };
    let mut last = at(edge, end - 1)?;
    let row_end = RowEnd::of(last.row()?.is_wrapped()?, last.cell()?.wide()?);
    // With the free column selected, the formatter adds the glyph after it.
    if row_end == RowEnd::WrapsEarly && edge > 0 {
        last = at(edge - 1, end - 1)?;
    }
    let mut from = (x, start);
    if loses_wraps() {
        for y in start..end - 1 {
            let tail = at(edge, y)?;
            let (cell, wraps) = (tail.cell()?, tail.row()?.is_wrapped()?);
            let end = RowEnd::of(wraps, cell.wide()?);
            let to = edge.saturating_sub(u16::from(end == RowEnd::WrapsEarly));
            if from.0 <= to {
                format_rows(terminal, (at(from.0, y)?, at(to, y)?), 1, out)?;
            }
            let next = at(0, y + 1)?.cell()?;
            let full = if end == RowEnd::WrapsEarly {
                let _ = write!(out.bytes, "\x1b[{}G", edge + 1);
                // A wide glyph goes over the edge by itself, but another may be there now.
                if next.wide()? != CellWide::Wide {
                    out.bytes.push(b' ');
                }
                true
            } else {
                cell.has_text()? || cell.wide()? == CellWide::SpacerTail
            };
            if end == RowEnd::Stops || !full {
                out.bytes.extend_from_slice(b"\r\n");
            } else if !next.has_text()? {
                // A space goes over the edge, and leaves an empty cell.
                out.bytes.extend_from_slice(b" \r\x1b[1K");
            }
            out.check()?;
            from = (0, y + 1);
        }
    }
    format_rows(terminal, (at(from.0, from.1)?, last), end - from.1, out)?;
    Ok(row_end)
}

/// Write from the first cell to the last one, both included, which are on `rows` rows.
fn format_rows(
    terminal: &GhosttyTerminal<'_>,
    (first, last): (GridRef<'_>, GridRef<'_>),
    rows: usize,
    out: &mut BoundedSnapshotBytes,
) -> Result<(), SynthesisError> {
    let cells = Selection::new(terminal, first, last, false);
    let mut formatter = phux_vt::selection_formatter(terminal, cells)?;
    formatter
        .set_format(Format::Vt)?
        .set_trim(false)?
        .set_unwrap(true)?
        .set_extras(Extras::NONE)?;
    // A row's buffer comes back for its next tick, with room for what it took before.
    let spare = out.bytes.capacity() - out.bytes.len();
    let guess = spare.max(rows * usize::from(terminal.cols()?));
    out.append_with(guess, |buffer| formatter.format_buf(buffer))
}

/// Whether the engine's formatter steps over blanks where a row wraps, which loses the wrap and can
/// lose the row. libghostty's does, and the Nix package for Intel Macs has that engine: there the
/// rows are formatted one by one. Goes away with libghostty.
pub(super) fn loses_wraps() -> bool {
    static LOSES: OnceLock<bool> = OnceLock::new();
    let probe = || -> Result<bool, SynthesisError> {
        let mut source = GhosttyTerminal::new(2, 2)?;
        source.vt_write(b"abc\x1b[2;1H\x1b[X");
        let at = |x, y| source.grid_ref(Point::Active(PointCoordinate { x, y }));
        let mut out = BoundedSnapshotBytes::new(usize::MAX);
        format_rows(&source, (at(0, 0)?, at(1, 1)?), 2, &mut out)?;
        let mut copy = GhosttyTerminal::new(2, 2)?;
        copy.vt_write(&out.bytes);
        let top = copy.grid_ref(Point::Active(PointCoordinate { x: 0, y: 0 }))?;
        Ok(!top.row()?.is_wrapped()?)
    };
    *LOSES.get_or_init(|| probe().unwrap_or(false))
}

/// Write one viewport row into `body`, which a diff places after `CUP` to the
/// row's first column and a pen reset, over whatever the client has there. It
/// starts from a fresh pen, so its bytes compare across ticks.
///
/// Erasing a row also clears its soft-wrap bit, and only printing over its
/// edge sets it: a row below a wrapped one first replays that row's last
/// glyph, and its own first one goes on over the edge. So a diff with a row
/// that wraps has the row below it too.
pub(super) fn paint_viewport_row(
    terminal: &GhosttyTerminal<'_>,
    y: u16,
    (above_wraps, wraps): (bool, bool),
    body: &mut Vec<u8>,
) -> Result<(), SynthesisError> {
    let mut out = BoundedSnapshotBytes::new(usize::MAX);
    out.bytes = std::mem::take(body);
    out.bytes.clear();
    let row = usize::from(y);
    let edge = terminal.cols()? - 1;
    // Either erases the whole row. They differ, so that a row that no longer wraps is sent again.
    out.bytes
        .extend_from_slice(if wraps { &b"\x1b[2K"[..] } else { b"\x1b[K" });
    let mut from = (0, row);
    if above_wraps && let Some(above) = y.checked_sub(1) {
        let last = Point::Viewport(PointCoordinate {
            x: edge,
            y: u32::from(above),
        });
        let tail = terminal.grid_ref(last)?.cell()?.wide()? == CellWide::SpacerTail;
        from = (edge - u16::from(tail), row - 1);
        write_cup(&mut out.bytes, above, from.0);
    }
    paint_rows(terminal, Point::Viewport, from, row + 1, &mut out)?;
    *body = out.bytes;
    Ok(())
}

/// How a row ends.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RowEnd {
    /// It soft-wraps at its edge.
    Wraps,
    /// It soft-wraps a column early, as a wide glyph did not fit there.
    WrapsEarly,
    /// The next row does not belong to it.
    Stops,
}

impl RowEnd {
    /// The end of a row with `last` in its last column.
    const fn of(wrapped: bool, last: CellWide) -> Self {
        match (wrapped, last) {
            (false, _) => Self::Stops,
            (true, CellWide::SpacerHead) => Self::WrapsEarly,
            (true, _) => Self::Wraps,
        }
    }
}

/// Reset (`DECSTR + ED 2 + CUP home`) then select the screen buffer, which
/// must precede any cell bytes (see [`emit_screen_mode`]).
pub(super) fn write_full_paint_prologue(
    out: &mut BoundedSnapshotBytes,
    terminal: &GhosttyTerminal<'_>,
) -> Result<(), SynthesisError> {
    out.write_all(b"\x1b[!p\x1b[2J\x1b[H")
        .map_err(|_| SynthesisError::LimitExceeded)?;
    emit_screen_mode(&mut out.bytes, terminal)?;
    out.check()
}

/// Replay supported Kitty state without charging unsupported payloads.
pub(super) fn replay_kitty_graphics_bounded(
    terminal: &GhosttyTerminal<'_>,
    out: &mut BoundedSnapshotBytes,
    image_protocols: phux_protocol::caps::ImageProtocolSet,
) -> Result<(), SynthesisError> {
    if !image_protocols.contains(phux_protocol::caps::ImageProtocol::KittyGraphics) {
        return Ok(());
    }
    let mut kitty_placements = libghostty_vt::kitty::graphics::PlacementIterator::new()?;
    // Full snapshots replace images as well as cells. ED 2 does not delete
    // Kitty placements, and d=A only deletes visible non-virtual placements.
    // The full ID range also removes stale Unicode-placeholder placements.
    out.write_all(b"\x1b_Ga=d,d=R,x=1,y=4294967295,q=2;\x1b\\")
        .map_err(|_| SynthesisError::LimitExceeded)?;
    let _ = kitty_replay::emit_kitty_graphics_snapshot(terminal, &mut kitty_placements, out)
        .map_err(|error| match error {
            kitty_replay::KittyReplayError::Io(_) => SynthesisError::LimitExceeded,
            error @ kitty_replay::KittyReplayError::Ghostty(_) => {
                SynthesisError::KittyReplay(error)
            }
        })?;
    Ok(())
}

/// End the scrollback prologue: SGR reset, then an `SU` scrolling history
/// into the client's scrollback. A last row that runs on into the viewport is
/// marked by printing past its edge; that glyph stays on the screen, where
/// the viewport replay clears it.
fn write_scrollback_scroll_off(
    out: &mut BoundedSnapshotBytes,
    row_count: usize,
    viewport_rows: u16,
    last: RowEnd,
) -> Result<(), SynthesisError> {
    out.write_all(b"\x1b[0m")
        .map_err(|_| SynthesisError::LimitExceeded)?;
    let past_edge = match last {
        RowEnd::Stops => "",
        RowEnd::Wraps => " ",
        RowEnd::WrapsEarly => "\u{3000}",
    };
    out.write_all(past_edge.as_bytes())
        .map_err(|_| SynthesisError::LimitExceeded)?;
    let most = viewport_rows - u16::from(last != RowEnd::Stops);
    let visible = u16::try_from(row_count).unwrap_or(most).min(most);
    if visible > 0 {
        write!(out, "\x1b[{visible}S").map_err(|_| SynthesisError::LimitExceeded)?;
    }
    Ok(())
}
