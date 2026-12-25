use super::{
    Blanks, BoundedSnapshotBytes, CellIterator, CellWide, GRAPHEME_INLINE, GhosttyTerminal,
    GridRef, Pen, Point, PointCoordinate, RowEnd, RowIterator, Snapshot, SnapshotSynthesizer,
    SynthesisError, cell_style, emit_cell_bounded, emit_screen_mode, encode_graphemes_bounded,
    history_row_is_wrapped, history_window_start, kitty_replay, viewport_row_is_wrapped,
    walk_viewport_rows, write_cup, write_reset_and_sgr_unresolved,
};
use std::io::Write as _;

use libghostty_vt::{
    screen::{CellContentTag, keys as cell},
    style::StyleColor,
    value::MultiSource as _,
};

impl<'alloc> SnapshotSynthesizer<'alloc> {
    /// History rows `[start, total)` as styled VT, rows joined by CRLF, then
    /// an SGR reset and an `SU` that scrolls them into the client's
    /// scrollback. Reads via `Point::History`, which never mutates the
    /// terminal.
    pub(super) fn scrollback_styled_bytes_bounded(
        terminal: &GhosttyTerminal<'alloc>,
        want: u32,
        viewport_rows: u16,
        max_bytes: usize,
    ) -> Result<Vec<u8>, SynthesisError> {
        let total = terminal.scrollback_rows()?;
        if total == 0 {
            return Ok(Vec::new());
        }
        let cols = terminal.cols()?;
        let start = history_window_start(total, want);
        let requested = (total - start)
            .checked_mul(usize::from(cols))
            .unwrap_or(max_bytes);
        let mut out = BoundedSnapshotBytes::with_capacity(max_bytes, requested)?;
        let mut row_count: usize = 0;
        let mut above = RowEnd::Stops;
        for y in start..total {
            // Printing on past the edge marks a wrap, as in the viewport.
            if row_count > 0 && above == RowEnd::Stops {
                out.write_all(b"\r\n")
                    .map_err(|_| SynthesisError::LimitExceeded)?;
            }
            above = emit_history_row_styled(terminal, cols, y, above, &mut out)?;
            row_count += 1;
        }
        if row_count == 0 {
            return Ok(Vec::new());
        }
        write_scrollback_scroll_off(&mut out, row_count, viewport_rows, above)?;
        Ok(out.into_inner())
    }
}

/// Capacity hint for a full bounded paint: two bytes per cell, falling back to
/// the ceiling itself when that product overflows.
pub(super) fn full_paint_hint(cols: u16, rows_n: u16, max_bytes: usize) -> usize {
    usize::from(cols)
        .checked_mul(usize::from(rows_n))
        .and_then(|cells| cells.checked_mul(2))
        .unwrap_or(max_bytes)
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

/// `CUP` to each viewport row and emit its cells within the byte ceiling.
/// A row below a soft-wrapped one skips the `CUP`: the row above ends with
/// the cursor's wrap pending at its edge, so printing on wraps onto this row
/// and marks the wrap, as no cursor move can.
pub(super) fn paint_all_rows_bounded<'alloc>(
    rows: &mut RowIterator<'alloc>,
    cells: &mut CellIterator<'alloc>,
    snapshot: &Snapshot<'alloc, '_>,
    (cols, rows_n): (u16, u16),
    out: &mut BoundedSnapshotBytes,
) -> Result<(), SynthesisError> {
    let mut prev_style: Option<Pen> = None;
    let mut blanks = Blanks::default();
    let mut above = RowEnd::Stops;
    walk_viewport_rows(rows, snapshot, rows_n, |row_index, row| {
        if above == RowEnd::Stops {
            write_cup(&mut out.bytes, row_index, 0);
            out.check()?;
        }
        let mut cell_iter = cells.update(row)?;
        blanks.begin_row(above);
        let mut last = CellWide::Narrow;
        while let Some(cell) = cell_iter.next() {
            last = cell.raw_cell()?.wide()?;
            if matches!(last, CellWide::SpacerHead | CellWide::SpacerTail) {
                continue;
            }
            if cell.graphemes_len()? == 0 {
                blanks.add(cell_style(cell)?, &mut out.bytes);
            } else {
                blanks.before_glyph(last, &mut out.bytes, &mut prev_style);
                emit_cell_bounded(cell, out, &mut prev_style)?;
            }
            out.check()?;
        }
        // Below the last row there is nothing to run on into.
        let wrapped = row_index + 1 < rows_n && viewport_row_is_wrapped(row)?;
        let end = RowEnd::of(wrapped, last);
        blanks.end_row((above, end), cols, &mut out.bytes, &mut prev_style);
        out.check()?;
        above = end;
        Ok(())
    })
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

/// Emit one history row as styled VT, and say how it ends. The pen restarts
/// every row. The rest of a row is always erased or written: a row that
/// scrolls in below a colored one starts out in that color.
fn emit_history_row_styled(
    terminal: &GhosttyTerminal<'_>,
    cols: u16,
    y: usize,
    above: RowEnd,
    out: &mut BoundedSnapshotBytes,
) -> Result<RowEnd, SynthesisError> {
    // History `y` is a `u32` in libghostty's coordinate space; clamp
    // defensively rather than truncate.
    let y = u32::try_from(y).unwrap_or(u32::MAX);
    let mut prev_style: Option<Pen> = None;
    let mut blanks = Blanks::default();
    blanks.begin_row(above);
    let mut last = CellWide::Narrow;
    for x in 0..cols {
        let point = Point::History(PointCoordinate { x, y });
        let grid_ref = terminal.grid_ref(point)?;
        let raw_cell = grid_ref.cell()?;
        let (Some(wide), Some(content)) =
            raw_cell.get_multi::<(cell::Wide, cell::ContentTag)>(Default::default())?
        else {
            return Err(libghostty_vt::Error::InvalidValue.into());
        };
        last = wide;
        if matches!(wide, CellWide::SpacerHead | CellWide::SpacerTail) {
            continue;
        }
        let mut style = grid_ref.style()?;
        // Erasure stores the background directly on blank cells.
        style.bg_color = match content {
            CellContentTag::BgColorPalette => StyleColor::Palette(raw_cell.bg_color_palette()?),
            CellContentTag::BgColorRgb => StyleColor::Rgb(raw_cell.bg_rgb_color()?),
            CellContentTag::Codepoint | CellContentTag::CodepointGrapheme => style.bg_color,
        };
        if !raw_cell.has_text()? {
            blanks.add(style, &mut out.bytes);
            out.check()?;
            continue;
        }
        blanks.before_glyph(wide, &mut out.bytes, &mut prev_style);
        let pen = (style, None, None);
        if prev_style.as_ref() != Some(&pen) {
            write_reset_and_sgr_unresolved(&mut out.bytes, &style);
            out.check()?;
            prev_style = Some(pen);
        }
        write_history_grapheme_bounded(&grid_ref, out)?;
    }
    let end = RowEnd::of(history_row_is_wrapped(terminal, y)?, last);
    blanks.end_row((above, end), cols, &mut out.bytes, &mut prev_style);
    out.check()?;
    Ok(end)
}

/// Write a history cell's grapheme (or a space) into the bounded buffer.
/// The heap retry is charged against the budget before allocating.
fn write_history_grapheme_bounded(
    grid_ref: &GridRef<'_>,
    out: &mut BoundedSnapshotBytes,
) -> Result<(), SynthesisError> {
    let mut inline = [char::from(0u8); GRAPHEME_INLINE];
    match grid_ref.graphemes(&mut inline) {
        Ok(0) => out
            .write_all(b" ")
            .map_err(|_| SynthesisError::LimitExceeded)?,
        Ok(n) => encode_graphemes_bounded(out, &inline[..n])?,
        Err(libghostty_vt::Error::OutOfSpace { required }) => {
            let allocation_bytes = required
                .checked_mul(std::mem::size_of::<char>())
                .ok_or(SynthesisError::LimitExceeded)?;
            if allocation_bytes > out.remaining() {
                return Err(SynthesisError::LimitExceeded);
            }
            let mut heap = Vec::new();
            heap.try_reserve_exact(required)
                .map_err(|_| SynthesisError::OutOfMemory)?;
            heap.resize(required, char::from(0_u8));
            let n = grid_ref.graphemes(&mut heap)?;
            encode_graphemes_bounded(out, &heap[..n])?;
        }
        Err(err) => return Err(err.into()),
    }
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
