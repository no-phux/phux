//! One terminal on the engine: input, scrolling, modes and text read-back.

use std::rc::Rc;

use super::abi::*;
use super::{NativeCodecError, Vt, check_status, to_wasm_usize};

/// The viewport's place in the scrollable screen, in rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scrollbar {
    /// Rows in the screen: scrollback plus the active area.
    pub total: u64,
    /// Screen row at the top of the viewport.
    pub offset: u64,
    /// Rows the viewport shows.
    pub len: u64,
}

/// An open terminal: a libghostty terminal grid + render state, driven by a
/// [`Vt`] engine. Feed it VT bytes with [`Terminal::write`] and read the grid
/// back with [`Terminal::rows_text`] (text) for rendering.
pub struct Terminal {
    pub(super) vt: Rc<Vt>,
    pub(super) term: u32,
    pub(super) state: u32,
    pub(super) iter_slot: u32,
    pub(super) cells_slot: u32,
    pub(super) scratch: u32,
    pub(super) style_buf: u32,
    pub(super) grapheme_buf: u32,
    /// The last grid read, whose rows [`Terminal::grid`] refreshes only
    /// where the engine marks them dirty.
    pub(super) grid: std::cell::RefCell<Option<super::Grid>>,
}

impl Terminal {
    /// Feed VT-encoded bytes (PTY output) through the terminal's parser.
    pub fn write(&self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let ptr = self.vt.wasm_alloc(data.len() as u32);
        self.vt.w_bytes(ptr, data);
        let args = [f64::from(self.term), f64::from(ptr), data.len() as f64];
        let _ = self.vt.call(&self.vt.vt_write, &args);
        self.vt.wasm_free(ptr, data.len() as u32);
    }

    /// Apply strict client-local scrollback byte and row budgets.
    pub fn set_history_budget(
        &self,
        max_bytes: usize,
        max_lines: usize,
    ) -> Result<(), NativeCodecError> {
        self.set_usize_option(TERMINAL_OPT_SCROLLBACK_MAX_BYTES, max_bytes)?;
        self.set_usize_option(TERMINAL_OPT_SCROLLBACK_MAX_LINES, max_lines)
    }

    fn set_usize_option(&self, option: f64, value: usize) -> Result<(), NativeCodecError> {
        self.vt
            .w_word(self.scratch, to_wasm_usize(value.max(1))?);
        let args = [f64::from(self.term), option, f64::from(self.scratch)];
        check_status(self.vt.call_i32(&self.vt.terminal_set, &args)?, 0)
    }

    /// Read back the engine's active scrollback byte and row budgets.
    pub fn history_budget(&self) -> Result<(usize, usize), NativeCodecError> {
        Ok((
            self.get_usize(TERMINAL_DATA_SCROLLBACK_MAX_BYTES)?,
            self.get_usize(TERMINAL_DATA_SCROLLBACK_MAX_LINES)?,
        ))
    }

    fn get_usize(&self, data: f64) -> Result<usize, NativeCodecError> {
        self.vt.w_u32(self.scratch, 0);
        let args = [f64::from(self.term), data, f64::from(self.scratch)];
        check_status(self.vt.call_i32(&self.vt.terminal_get, &args)?, 0)?;
        Ok(self.vt.r_u32(self.scratch) as usize)
    }

    /// Resize the terminal grid to `cols`×`rows` (cell pixel size is advisory).
    pub fn resize(&self, cols: u16, rows: u16, cell_w_px: u32, cell_h_px: u32) {
        let (cols, rows) = (f64::from(cols), f64::from(rows));
        let args = [
            f64::from(self.term),
            cols,
            rows,
            f64::from(cell_w_px),
            f64::from(cell_h_px),
        ];
        let _ = self.vt.call(&self.vt.resize, &args);
    }

    /// Scroll the viewport `rows` rows (negative is up, into scrollback).
    /// The engine clamps at both ends; [`Self::grid`] and
    /// [`Self::rows_text`] read the viewport, and new output leaves a
    /// scrolled viewport where it is.
    pub fn scroll_viewport(&self, rows: i32) {
        self.scroll(SCROLL_VIEWPORT_DELTA, rows);
    }

    /// Return the viewport to the active area (the live screen).
    pub fn scroll_to_bottom(&self) {
        self.scroll(SCROLL_VIEWPORT_BOTTOM, 0);
    }

    /// The window title the program set (OSC 0 or OSC 2), empty when none.
    /// Invalid UTF-8 is replaced, and a title is cut at 1 KiB.
    #[must_use]
    pub fn title(&self) -> String {
        let vt = &*self.vt;
        // GhosttyString: { ptr, len }, which the scratch has room for.
        vt.w_word(self.scratch, 0);
        vt.w_word(self.scratch + WORD, 0);
        let status = self.term_get(TERMINAL_DATA_TITLE, self.scratch);
        let (ptr, len) = (vt.r_u32(self.scratch), vt.r_u32(self.scratch + WORD));
        if status != GHOSTTY_SUCCESS || ptr == 0 || len == 0 {
            return String::new();
        }
        let len = len.min(MAX_TITLE_BYTES);
        let bytes = vt.bytes().subarray(ptr, ptr + len).to_vec();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// Whether the viewport is scrolled back from the active area.
    #[must_use]
    pub fn viewport_scrolled(&self) -> bool {
        self.term_u32(TERMINAL_DATA_VIEWPORT_ACTIVE) == 0
    }

    /// Where the viewport sits in the scrollable screen.
    #[must_use]
    pub fn scrollbar(&self) -> Scrollbar {
        let vt = &*self.vt;
        let mut bar = Scrollbar {
            total: 0,
            offset: 0,
            len: 0,
        };
        // GhosttyTerminalScrollbar: three u64 fields.
        let Ok(out) = vt.alloc_zeroed(24) else {
            return bar;
        };
        if self.term_get(TERMINAL_DATA_SCROLLBAR, out) == GHOSTTY_SUCCESS {
            let read =
                |at: u32| u64::from(vt.r_u32(out + at)) | u64::from(vt.r_u32(out + at + 4)) << 32;
            bar = Scrollbar {
                total: read(0),
                offset: read(8),
                len: read(16),
            };
        }
        vt.wasm_free(out, 24);
        bar
    }

    /// Scroll so screen row `row` (0 is the oldest scrollback row) is the
    /// viewport's top row. The engine stops at the live screen.
    pub fn scroll_to_row(&self, row: u64) {
        self.scroll(SCROLL_VIEWPORT_TOP, 0);
        let delta = i32::try_from(row).unwrap_or(i32::MAX);
        if delta > 0 {
            self.scroll(SCROLL_VIEWPORT_DELTA, delta);
        }
    }

    /// Whether a BEL rang since the last call. A BEL that terminates an OSC
    /// string is not a bell. Always `false` when the host could not install
    /// the engine's bell callback.
    pub fn take_bell(&self) -> bool {
        self.vt
            .bell
            .as_ref()
            .is_some_and(|bell| bell.take(self.term))
    }

    /// Whether the program enabled any mouse tracking mode (DECSET 9, 1000,
    /// 1002, or 1003).
    #[must_use]
    pub fn mouse_tracking(&self) -> bool {
        self.term_u32(TERMINAL_DATA_MOUSE_TRACKING) != 0
    }

    /// Whether DEC private mode `mode` (for example 1003) is set.
    #[must_use]
    pub fn dec_mode(&self, mode: u16) -> bool {
        let vt = &*self.vt;
        // A `GhosttyMode` with the ANSI bit (15) clear, and `value` cleared.
        vt.w_u32(self.scratch, u32::from(mode & 0x7fff));
        self.term_get(TERMINAL_DATA_MODE, self.scratch) == GHOSTTY_SUCCESS
            && vt.r_u8(self.scratch + MODE_CONFIG_VALUE_OFFSET) != 0
    }

    /// Plain text of every row of the active screen, oldest scrollback row
    /// first: one entry per row, soft wraps not joined, trailing blanks and
    /// trailing blank rows dropped. The engine's own formatter writes it in
    /// one call, which is what makes searching the whole history cheap.
    #[must_use]
    pub fn screen_rows(&self) -> Vec<String> {
        match self.formatted_text(0, false) {
            Some(text) if !text.is_empty() => text.split('\n').map(str::to_owned).collect(),
            _ => Vec::new(),
        }
    }

    /// Format plain, trimmed terminal text using the 1.0 option-based API.
    fn formatted_text(&self, selection: u32, unwrap: bool) -> Option<String> {
        let vt = &*self.vt;
        let slot = vt.alloc_zeroed(WORD).ok()?;
        let args = [0.0, f64::from(slot), f64::from(self.term)];
        let status = vt.status(&vt.formatter_new, &args);
        let formatter = vt.r_u32(slot);
        vt.wasm_free(slot, WORD);
        if status != GHOSTTY_SUCCESS || formatter == 0 {
            return None;
        }
        let text = self.format_with_options(formatter, selection, unwrap);
        let _ = vt.call(&vt.formatter_free, &[f64::from(formatter)]);
        text
    }

    fn format_with_options(&self, formatter: u32, selection: u32, unwrap: bool) -> Option<String> {
        let vt = &*self.vt;
        vt.w_u32(self.scratch, u32::from(unwrap));
        for (option, value) in [
            (FORMATTER_OPT_UNWRAP, self.scratch),
            (FORMATTER_OPT_SELECTION, selection),
        ] {
            let args = [f64::from(formatter), option, f64::from(value)];
            if vt.status(&vt.formatter_set, &args) != GHOSTTY_SUCCESS {
                return None;
            }
        }
        vt.allocated_output(|out_ptr, out_len| {
            let args = [
                f64::from(formatter),
                0.0,
                f64::from(out_ptr),
                f64::from(out_len),
            ];
            vt.status(&vt.formatter_format, &args)
        })
    }

    /// The text between two viewport cells `(col, row)`, both included and
    /// in either order, as the engine copies it: wide characters without
    /// their spacer cells, soft-wrapped rows joined, trailing blanks trimmed.
    /// `None` when a cell is outside the viewport or nothing is there.
    #[must_use]
    pub fn selection_text(&self, anchor: (u16, u16), head: (u16, u16)) -> Option<String> {
        let vt = &*self.vt;
        let selection = vt.alloc_zeroed(SELECTION_SIZE).ok()?;
        let resolved = self.viewport_ref(anchor, selection)
            && self.viewport_ref(head, selection + GRID_REF_SIZE);
        let text = resolved
            .then(|| self.formatted_text(selection, true))
            .flatten();
        vt.wasm_free(selection, SELECTION_SIZE);
        text.filter(|text| !text.is_empty())
    }

    /// The OSC 8 hyperlink URI of the viewport cell `(col, row)`, if the
    /// program linked it.
    #[must_use]
    pub fn hyperlink_at(&self, col: u16, row: u16) -> Option<String> {
        let vt = &*self.vt;
        let grid_ref = vt.alloc_zeroed(GRID_REF_SIZE).ok()?;
        let uri = self.hyperlink_of(grid_ref, (col, row));
        vt.wasm_free(grid_ref, GRID_REF_SIZE);
        uri
    }

    fn hyperlink_of(&self, grid_ref: u32, cell: (u16, u16)) -> Option<String> {
        let vt = &*self.vt;
        if !self.viewport_ref(cell, grid_ref) {
            return None;
        }
        // A null buffer asks for the size: success means no link.
        vt.w_u32(self.scratch, 0);
        let args = [f64::from(grid_ref), 0.0, 0.0, f64::from(self.scratch)];
        let status = vt.status(&vt.hyperlink_uri, &args);
        let needed = vt.r_u32(self.scratch);
        if status != GHOSTTY_OUT_OF_SPACE || needed == 0 || needed > MAX_HYPERLINK_BYTES {
            return None;
        }
        let buf = vt.alloc_zeroed(needed).ok()?;
        let args = [
            f64::from(grid_ref),
            f64::from(buf),
            f64::from(needed),
            f64::from(self.scratch),
        ];
        let status = vt.status(&vt.hyperlink_uri, &args);
        let written = vt.r_u32(self.scratch).min(needed);
        let uri = (status == GHOSTTY_SUCCESS && written > 0).then(|| {
            String::from_utf8_lossy(&vt.bytes().subarray(buf, buf + written).to_vec()).into_owned()
        });
        vt.wasm_free(buf, needed);
        uri
    }

    /// Resolve the viewport cell `(col, row)` into the `GhosttyGridRef` at
    /// `out`. Returns whether the cell exists.
    fn viewport_ref(&self, (col, row): (u16, u16), out: u32) -> bool {
        let vt = &*self.vt;
        let Ok(point) = vt.alloc_zeroed(POINT_SIZE) else {
            return false;
        };
        vt.w_u32(point, POINT_TAG_VIEWPORT);
        vt.w_u32(point + 8, u32::from(col));
        vt.w_u32(point + 12, u32::from(row));
        let args = [f64::from(self.term), f64::from(point), f64::from(out)];
        let status = vt.status(&vt.grid_ref, &args);
        vt.wasm_free(point, POINT_SIZE);
        status == GHOSTTY_SUCCESS
    }

    fn scroll(&self, tag: u32, delta: i32) {
        let vt = &*self.vt;
        let behavior = vt.wasm_alloc(SCROLL_VIEWPORT_SIZE);
        if behavior == 0 {
            return;
        }
        vt.w_bytes(behavior, &[0; SCROLL_VIEWPORT_SIZE as usize]);
        vt.w_u32(behavior, tag);
        let value = i64::from(delta).to_le_bytes();
        vt.w_bytes(behavior + SCROLL_VIEWPORT_VALUE_OFFSET, &value);
        let args = [f64::from(self.term), f64::from(behavior)];
        let _ = vt.call(&vt.scroll_viewport, &args);
        vt.wasm_free(behavior, SCROLL_VIEWPORT_SIZE);
    }

    /// `ghostty_terminal_get` of `tag` into `out`.
    pub(super) fn term_get(&self, tag: f64, out: u32) -> i32 {
        let vt = &*self.vt;
        vt.status(
            &vt.terminal_get,
            &[f64::from(self.term), tag, f64::from(out)],
        )
    }

    /// Read a u32-valued terminal data field via `ghostty_terminal_get`.
    /// Zeroes the scratch first so a narrower write (e.g. a bool) reads cleanly.
    pub(super) fn term_u32(&self, tag: f64) -> u32 {
        self.vt.w_u32(self.scratch, 0);
        let _ = self.term_get(tag, self.scratch);
        self.vt.r_u32(self.scratch)
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        // The allocator may hand this handle to a later terminal.
        let _ = self.take_bell();
        let vt = &*self.vt;
        let (row_iterator, cells) = (vt.r_u32(self.iter_slot), vt.r_u32(self.cells_slot));
        let _ = vt.call(&vt.row_iter_free, &[f64::from(row_iterator)]);
        let _ = vt.call(&vt.cells_free, &[f64::from(cells)]);
        let _ = vt.call(&vt.rs_free, &[f64::from(self.state)]);
        let _ = vt.call(&vt.terminal_free, &[f64::from(self.term)]);
        vt.wasm_free(self.iter_slot, WORD);
        vt.wasm_free(self.cells_slot, WORD);
        vt.wasm_free(self.scratch, SCRATCH_SIZE);
        vt.wasm_free(self.style_buf, CELL_STYLE_SIZE);
        vt.wasm_free(self.grapheme_buf, GRAPHEME_SCRATCH_SIZE);
    }
}
