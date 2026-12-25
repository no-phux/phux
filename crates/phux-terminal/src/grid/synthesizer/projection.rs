use super::{
    CellColor, CellInfo, CellIteration, CellIterator, CellSemanticContent, CellStyle, CellWide,
    CursorState, Extras, GhosttyTerminal, Point, PointCoordinate, RenderWalk, RowIteration,
    SCHEMA_VERSION, SCROLLBACK_ALL, ScreenState, ScrollbackWindow, Selection, SemanticContent,
    SnapshotSynthesizer, SoftWrap, SynthesisError, TRUNCATED_ROW_WINDOW, ViewportProjection,
    grid_dims, viewport_row_is_wrapped, walk_viewport_rows,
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
    ///
    /// Reads through the tick's pooled render state without clearing its
    /// dirty flags (see `project_viewport`), so the next tick stays
    /// incremental.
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

    /// Walk the live viewport into the projection
    /// [`Self::screen_state_with_scrollback`] reports.
    ///
    /// Walks the tick's pool, which is a correct live copy: it rebuilds on a
    /// geometry change or after a foreign walk ([`Self::pool_walk_generation`]).
    /// It clears no dirty flag, row or global, so what the walk pulled from
    /// the terminal is still pending for the next [`Self::prepare_tick`]: the
    /// agent detector's scan never turns the next tick into a full render.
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

        let mut lines: Vec<String> = Vec::with_capacity(usize::from(rows_n));
        // Soft-wrap bits, always reported so a consumer can
        // tell "nothing wraps" from "older server".
        let mut wrapped_lines: Vec<u32> = Vec::new();
        let mut cluster = String::new();
        walk_viewport_rows(rows_pool, &snapshot, rows_n, |row_index, row| {
            if viewport_row_is_wrapped(row)? {
                wrapped_lines.push(u32::from(row_index));
            }
            lines.push(project_row_text(
                cells_pool,
                row,
                cols,
                row_index,
                &mut cell_infos,
                &mut cluster,
            )?);
            Ok(())
        })?;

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
            lines: history_text(terminal, cols, start, total)?,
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

/// Project one viewport row to its right-trimmed plain text, recording each
/// cell's [`CellInfo`] into `cell_infos` when the caller asked for cells.
fn project_row_text<'alloc>(
    cells_pool: &mut CellIterator<'alloc>,
    row: &RowIteration<'alloc, '_>,
    cols: u16,
    row_index: u16,
    cell_infos: &mut Option<Vec<CellInfo>>,
    cluster: &mut String,
) -> Result<String, SynthesisError> {
    let mut buf = String::with_capacity(usize::from(cols));
    let mut col_index: u16 = 0;
    let mut cell_iter = cells_pool.update(row)?;
    while let Some(cell) = cell_iter.next() {
        let wide = cell.raw_cell()?.wide()?;
        if matches!(wide, CellWide::SpacerTail) {
            // Wide-cell tail: the base glyph already covers this column.
            continue;
        }
        record_cell_info(cell_infos, cell, row_index, col_index)?;
        cell.graphemes_utf8(cluster)?;
        buf.push_str(if cluster.is_empty() { " " } else { cluster });
        // Advance by display width so columns match the grid (and cursor.x).
        col_index = col_index.saturating_add(if matches!(wide, CellWide::Wide) { 2 } else { 1 });
    }
    Ok(buf.trim_end().to_owned())
}

/// Record this cell's sparse [`CellInfo`] projection, if the caller asked for
/// cells and the cell carries a style or semantic mark worth reporting.
fn record_cell_info(
    cell_infos: &mut Option<Vec<CellInfo>>,
    cell: &CellIteration<'_, '_>,
    row_index: u16,
    col_index: u16,
) -> Result<(), SynthesisError> {
    let Some(infos) = cell_infos.as_mut() else {
        return Ok(());
    };
    if let Some(info) = collect_cell(cell, row_index, col_index)? {
        infos.push(info);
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
pub(super) fn history_row_is_wrapped(
    terminal: &GhosttyTerminal<'_>,
    y: u32,
) -> Result<bool, SynthesisError> {
    let head = Point::History(PointCoordinate { x: 0, y });
    Ok(terminal.grid_ref(head)?.row()?.is_wrapped()?)
}

/// Format physical rows in batches to bound scratch space on long histories.
fn history_text(
    terminal: &GhosttyTerminal<'_>,
    cols: u16,
    start: usize,
    total: usize,
) -> Result<Vec<String>, SynthesisError> {
    const BATCH: usize = 128;
    let at = |x, y| {
        Point::History(PointCoordinate {
            x,
            y: u32::try_from(y).unwrap_or(u32::MAX),
        })
    };
    let mut lines = Vec::with_capacity(total - start);
    for first in (start..total).step_by(BATCH) {
        let end = first.saturating_add(BATCH).min(total);
        let text = plain_rows(terminal, at(0, first), at(cols.saturating_sub(1), end - 1))?;
        lines.extend(text.split('\n').map(|line| line.trim_end().to_owned()));
        // Plain output omits trailing blank rows even with trimming disabled.
        lines.resize_with(end - start, String::new);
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
