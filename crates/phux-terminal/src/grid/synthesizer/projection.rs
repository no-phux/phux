use super::{
    CellColor, CellInfo, CellIteration, CellIterator, CellSemanticContent, CellStyle, CellWide,
    CursorState, Extras, GhosttyTerminal, Point, PointCoordinate, RenderWalk, RowIteration,
    SCHEMA_VERSION, SCROLLBACK_ALL, ScreenState, ScrollbackWindow, Selection, SemanticContent,
    SnapshotSynthesizer, SoftWrap, SynthesisError, TRUNCATED_ROW_WINDOW, TerminalGeneration,
    ViewportProjection, grid_dims, viewport_row_is_wrapped, walk_viewport_rows,
};

impl<'alloc> SnapshotSynthesizer<'alloc> {
    /// Project the viewport into a structured [`ScreenState`]
    /// for agents: text rows and cursor, no VT bytes, no side effects.
    pub fn screen_state(
        &mut self,
        terminal: &GhosttyTerminal<'alloc>,
        pane: u32,
    ) -> Result<ScreenState, SynthesisError> {
        self.screen_state_with_scrollback(terminal, pane, None, false)
    }

    /// Like [`Self::screen_state`], plus up to `scrollback` history rows
    /// (`None`, [`SCROLLBACK_ALL`], or `Some(n)` as in
    /// [`Self::synthesize_with_scrollback`]). History is read via
    /// `Point::History`, which neither scrolls nor mutates the terminal.
    ///
    /// With `cells`, also collects a sparse [`ScreenState::cells`] of
    /// non-default-style or OSC-133-marked cells (see `collect_cell`).
    pub fn screen_state_with_scrollback(
        &mut self,
        terminal: &GhosttyTerminal<'alloc>,
        pane: u32,
        scrollback: Option<u32>,
        cells: bool,
    ) -> Result<ScreenState, SynthesisError> {
        // Read history before borrowing the render state: `grid_ref`
        // references die at the next terminal operation, so copy eagerly.
        let history = match scrollback {
            None => ScrollbackWindow::default(),
            Some(want) => Self::scrollback_window(terminal, want)?,
        };

        let title = pane_title(terminal);
        let view = self.project_viewport(terminal, cells)?;

        Ok(ScreenState {
            schema_version: SCHEMA_VERSION,
            pane,
            at: None,
            cols: view.cols,
            rows: view.rows,
            cursor: view.cursor,
            lines: view.lines,
            scrollback: history.lines,
            cells: view.cells,
            soft_wrap: Some(SoftWrap {
                lines: view.wrapped,
                scrollback: history.wrapped,
            }),
            truncated: history.truncated,
            truncated_reason: history.truncated.then(|| TRUNCATED_ROW_WINDOW.to_owned()),
            title,
            // Filled by `Self::render_screen` when the request asks for it.
            rendered: None,
            rendered_error: None,
        })
    }

    /// The generation a walk of the pool passes to [`RenderPool::begin`],
    /// bumped first (forcing a rebuild) if a foreign walk drained the
    /// terminal's dirty bits since the last one.
    const fn pool_walk_generation(&mut self) -> TerminalGeneration {
        if self.foreign_walk.replace(false) {
            self.pool_generation = self.pool_generation.wrapping_add(1);
        }
        self.pool_generation
    }

    /// Record that `terminal` was walked through a render state other than
    /// the pool.
    pub(super) fn note_foreign_walk(&self) {
        self.foreign_walk.set(true);
    }

    /// Walk the live viewport into the projection
    /// [`Self::screen_state_with_scrollback`] reports.
    ///
    /// Walks the pool, which is a correct live copy: it rebuilds on a geometry
    /// change or after a foreign walk ([`Self::pool_walk_generation`]).
    fn project_viewport(
        &mut self,
        terminal: &GhosttyTerminal<'alloc>,
        cells: bool,
    ) -> Result<ViewportProjection, SynthesisError> {
        let generation = self.pool_walk_generation();
        let RenderWalk {
            snapshot,
            rows: rows_pool,
            cells: cells_pool,
        } = self.pool.begin(terminal, generation)?;
        let (cols, rows_n) = grid_dims(&snapshot)?;

        let cursor = snapshot.cursor_viewport()?.map(|c| CursorState {
            x: c.x,
            y: c.y,
            visible: snapshot.cursor_visible().unwrap_or(true),
        });

        // Only allocate the cells vec when the caller asked; the common
        // `--cells`-absent snapshot pays nothing.
        let mut cell_infos: Option<Vec<CellInfo>> = cells.then(Vec::new);

        // Soft-wrap bits, always reported so a consumer can
        // tell "nothing wraps" from "older server".
        let mut wrapped_lines: Vec<u32> = Vec::new();
        walk_viewport_rows(rows_pool, &snapshot, rows_n, |row_index, row| {
            if viewport_row_is_wrapped(row)? {
                wrapped_lines.push(u32::from(row_index));
            }
            if let Some(infos) = &mut cell_infos {
                collect_row(cells_pool, row, row_index, infos)?;
            }
            Ok(())
        })?;
        let lines = rows_text(terminal, Point::Viewport, (0, usize::from(rows_n)))?;

        Ok(ViewportProjection {
            cols,
            rows: rows_n,
            cursor,
            lines,
            wrapped: wrapped_lines,
            cells: cell_infos,
        })
    }

    /// Read history rows above the viewport as right-trimmed strings, oldest
    /// first, with soft-wrap bits. `want` follows [`SCROLLBACK_ALL`]
    /// semantics. History `y = 0` is the oldest retained row.
    ///
    /// `truncated` is true exactly when older retained rows fell outside the
    /// window; it says nothing about rows libghostty already evicted.
    fn scrollback_window(
        terminal: &GhosttyTerminal<'alloc>,
        want: u32,
    ) -> Result<ScrollbackWindow, SynthesisError> {
        let total = terminal.scrollback_rows()?;
        if total == 0 {
            return Ok(ScrollbackWindow::default());
        }
        let cols = terminal.cols()?;
        let start = history_window_start(total, want);

        let mut wrapped: Vec<u32> = Vec::new();
        for (index, y) in (start..total).enumerate() {
            // `total` came from a C count; clamp rather than truncate.
            let y = u32::try_from(y).unwrap_or(u32::MAX);
            // Wrap indices are into the returned window, not into history.
            if cols > 0 && history_row_is_wrapped(terminal, y)? {
                wrapped.push(u32::try_from(index).unwrap_or(u32::MAX));
            }
        }
        Ok(ScrollbackWindow {
            lines: rows_text(terminal, Point::History, (start, total))?,
            wrapped,
            truncated: start > 0,
        })
    }
}

/// The pane's OSC 0/2 title, or `None` when unset (never `Some("")`).
fn pane_title(terminal: &GhosttyTerminal<'_>) -> Option<String> {
    terminal
        .title()
        .ok()
        .filter(|t| !t.is_empty())
        .map(|title| crate::actor::plain_title(&String::from_utf8_lossy(title)))
}

/// Collect the [`CellInfo`] of each cell in a viewport row that has a style or
/// semantic mark worth reporting.
fn collect_row<'alloc>(
    cells_pool: &mut CellIterator<'alloc>,
    row: &RowIteration<'alloc, '_>,
    row_index: u16,
    infos: &mut Vec<CellInfo>,
) -> Result<(), SynthesisError> {
    let mut cell_iter = cells_pool.update(row)?;
    for col in 0_u16.. {
        let Some(cell) = cell_iter.next() else {
            break;
        };
        // The base glyph already covers its tail's column.
        if cell.raw_cell()?.wide()? != CellWide::SpacerTail {
            infos.extend(collect_cell(cell, row_index, col)?);
        }
    }
    Ok(())
}

/// Start of the history window: the `want` rows nearest the viewport.
pub(super) fn history_window_start(total: usize, want: u32) -> usize {
    if want == SCROLLBACK_ALL {
        0
    } else {
        total.saturating_sub(usize::try_from(want).unwrap_or(usize::MAX))
    }
}

/// Soft-wrap bit of one history row: true when it continues onto the next.
fn history_row_is_wrapped(terminal: &GhosttyTerminal<'_>, y: u32) -> Result<bool, SynthesisError> {
    let head = Point::History(PointCoordinate { x: 0, y });
    Ok(terminal.grid_ref(head)?.row()?.is_wrapped()?)
}

/// Rows `[start, end)` of `space`, right-trimmed. In batches, which bounds the
/// scratch space for a long history.
fn rows_text(
    terminal: &GhosttyTerminal<'_>,
    space: fn(PointCoordinate) -> Point,
    (start, end): (usize, usize),
) -> Result<Vec<String>, SynthesisError> {
    const BATCH: usize = 128;
    let cols = terminal.cols()?;
    let at = |x, y| {
        let y = u32::try_from(y).unwrap_or(u32::MAX);
        space(PointCoordinate { x, y })
    };
    let mut lines = Vec::with_capacity(end - start);
    for first in (start..end).step_by(BATCH) {
        let next = first.saturating_add(BATCH).min(end);
        let text = plain_rows(terminal, at(0, first), at(cols.saturating_sub(1), next - 1))?;
        lines.extend(text.split('\n').map(|line| line.trim_end().to_owned()));
        // Plain output omits trailing blank rows even with trimming disabled.
        lines.resize_with(next - start, String::new);
    }
    Ok(lines)
}

/// The rows from `first` to `last` as plain text, one line each: untrimmed,
/// since the formatter can discard clusters based on a space, and without
/// the blank rows at the end.
pub(super) fn plain_rows(
    terminal: &GhosttyTerminal<'_>,
    first: Point,
    last: Point,
) -> Result<String, SynthesisError> {
    let selection = Selection::new(
        terminal,
        terminal.grid_ref(first)?,
        terminal.grid_ref(last)?,
        false,
    );
    let mut formatter = phux_vt::selection_formatter(terminal, selection)?;
    formatter.set_trim(false)?.set_extras(Extras::NONE)?;
    let bytes = formatter.format_alloc(None)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| SynthesisError::Buffer)?;
    Ok(text.to_owned())
}

/// Project a viewport cell into a [`CellInfo`], or `None` for a plain cell
/// (no non-default style, no OSC-133 mark), keeping [`ScreenState::cells`]
/// sparse. Wide-cell tails are skipped by the caller.
///
/// The style mapping is the shared [`phux_vt::cell_style`]; the TUI render
/// path and `phux-record` keep their own dense walks, and
/// `cell_projection_conformance.rs` keeps the three walks in agreement.
fn collect_cell(
    cell: &CellIteration<'_, '_>,
    row: u16,
    col: u16,
) -> Result<Option<CellInfo>, SynthesisError> {
    let style = cell.style()?;
    // libghostty defaults every cell to `Output`, so only `Input`/`Prompt`
    // carry information.
    let semantic = match cell.raw_cell()?.semantic_content()? {
        CellSemanticContent::Output => None,
        CellSemanticContent::Input => Some(SemanticContent::Input),
        CellSemanticContent::Prompt => Some(SemanticContent::Prompt),
    };

    let cell_style = phux_vt::cell_style(&style, cell.fg_color()?, cell.bg_color()?);

    // Sparse: drop cells that carry nothing an agent could act on.
    if semantic.is_none() && cell_style == DEFAULT_CELL_STYLE {
        return Ok(None);
    }

    Ok(Some(CellInfo {
        col,
        row,
        semantic,
        style: cell_style,
    }))
}

/// The all-off, all-default [`CellStyle`] — the sentinel `collect_cell`
/// compares against to keep the cells projection sparse.
const DEFAULT_CELL_STYLE: CellStyle = CellStyle {
    bold: false,
    faint: false,
    italic: false,
    underline: false,
    blink: false,
    inverse: false,
    invisible: false,
    strikethrough: false,
    overline: false,
    fg: CellColor::Default,
    bg: CellColor::Default,
};
