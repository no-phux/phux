//! The styled grid a renderer paints, read back from the render state.

use super::Terminal;
use super::abi::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

/// One rendered cell: its base grapheme and resolved fg/bg (None = use the
/// grid default).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridCell {
    /// Base grapheme (combining marks are dropped for now).
    pub ch: char,
    pub fg: Option<Rgb>,
    pub bg: Option<Rgb>,
    /// SGR inverse (7), before the renderer applies terminal defaults.
    pub inverse: bool,
}

const BLANK: GridCell = GridCell {
    ch: ' ',
    fg: None,
    bg: None,
    inverse: false,
};

/// A full styled snapshot of the visible grid, ready for a renderer. `cells` is
/// row-major, `cols * rows` long.
#[derive(Clone, Debug)]
pub struct Grid {
    pub cols: u16,
    pub rows: u16,
    /// The terminal palette's defaults.
    pub default_fg: Rgb,
    pub default_bg: Rgb,
    pub cells: Vec<GridCell>,
    /// Cursor column (0-indexed) within the active area.
    pub cursor_col: u16,
    /// Cursor row (0-indexed) within the active area.
    pub cursor_row: u16,
    /// Whether the cursor is visible (DEC mode 25).
    pub cursor_visible: bool,
}

impl Terminal {
    /// Read the visible grid back as one `String` per row (text only; styling
    /// is read separately by the renderer). Trailing blanks are trimmed.
    #[must_use]
    pub fn rows_text(&self) -> Vec<String> {
        self.update_render_state();
        let mut lines = Vec::new();
        self.for_each_row(|cells| {
            let mut line = String::new();
            while self.next_cell(cells) {
                line.push(self.cell_base_char(cells));
            }
            lines.push(line.trim_end().to_string());
        });
        lines
    }

    fn update_render_state(&self) {
        let vt = &*self.vt;
        let args = [f64::from(self.state), f64::from(self.term)];
        let _ = vt.call(&vt.rs_update, &args);
    }

    /// Walk the render state's rows, handing `row` each row's cell iterator.
    fn for_each_row(&self, mut row: impl FnMut(u32)) {
        let vt = &*self.vt;
        // Binding rewrites `iter_slot` (and, per row, `cells_slot`) in place.
        let _ = self.rs_get(RENDER_STATE_DATA_ROW_ITERATOR, self.iter_slot);
        let iter = vt.r_u32(self.iter_slot);
        while vt.status(&vt.row_iter_next, &[f64::from(iter)]) != 0 {
            let args = [
                f64::from(iter),
                RENDER_STATE_ROW_DATA_CELLS,
                f64::from(self.cells_slot),
            ];
            let _ = vt.call(&vt.row_get, &args);
            row(vt.r_u32(self.cells_slot));
        }
    }

    fn next_cell(&self, cells: u32) -> bool {
        self.vt.status(&self.vt.cells_next, &[f64::from(cells)]) != 0
    }

    /// The base grapheme of the current cell (or space if blank/unreadable).
    fn cell_base_char(&self, cells: u32) -> char {
        let vt = &*self.vt;
        vt.w_word(self.grapheme_buf, self.grapheme_buf + CODEPOINT_BUFFER_SIZE);
        vt.w_word(self.grapheme_buf + WORD, 1);
        vt.w_word(self.grapheme_buf + 2 * WORD, 0);
        let status = self.cells_get(cells, ROW_CELLS_DATA_GRAPHEMES_BUF, self.grapheme_buf);
        // The grid intentionally exposes only the base codepoint. A cluster
        // longer than one returns OUT_OF_SPACE after writing that prefix.
        if !matches!(status, GHOSTTY_SUCCESS | GHOSTTY_OUT_OF_SPACE)
            || vt.r_u32(self.grapheme_buf + 2 * WORD) == 0
        {
            return ' ';
        }
        char::from_u32(vt.r_u32(self.grapheme_buf + CODEPOINT_BUFFER_SIZE)).unwrap_or(' ')
    }

    /// Read the full styled grid for rendering: per-cell grapheme + resolved
    /// fg/bg, plus the terminal's default fg/bg. Rows are padded to `cols`.
    ///
    /// Only rows the engine marks dirty since the last read are read back;
    /// the rest come from that read. A cell costs several engine calls, so a
    /// 200x60 screen read whole every frame held the page's main thread.
    #[must_use]
    pub fn grid(&self) -> Grid {
        self.update_render_state();
        let cols = self.rs_u32(RENDER_STATE_DATA_COLS) as u16;
        let rows = self.rs_u32(RENDER_STATE_DATA_ROWS) as u16;
        let default_fg = self.rs_color(RENDER_STATE_DATA_COLOR_FG).unwrap_or(Rgb {
            r: 0xd7,
            g: 0xd7,
            b: 0xdd,
        });
        let default_bg = self.rs_color(RENDER_STATE_DATA_COLOR_BG).unwrap_or(Rgb {
            r: 0x0b,
            g: 0x0b,
            b: 0x0f,
        });
        let width = usize::from(cols);
        let cached = self
            .grid
            .take()
            .filter(|grid| grid.cols == cols && grid.rows == rows);
        let fresh = cached.is_none();
        let mut grid = cached.unwrap_or_else(|| Grid {
            cols,
            rows,
            default_fg,
            default_bg,
            cells: vec![BLANK; width * usize::from(rows)],
            cursor_col: 0,
            cursor_row: 0,
            cursor_visible: false,
        });
        self.for_each_dirty_row(fresh, |y, cell_iter| {
            let start = usize::from(y) * width;
            let Some(row) = grid.cells.get_mut(start..start + width) else {
                return;
            };
            let mut filled = 0;
            while filled < row.len() && self.next_cell(cell_iter) {
                row[filled] = GridCell {
                    ch: self.cell_base_char(cell_iter),
                    fg: self.cell_color(cell_iter, ROW_CELLS_DATA_FG_COLOR),
                    bg: self.cell_color(cell_iter, ROW_CELLS_DATA_BG_COLOR),
                    inverse: self.cell_inverse(cell_iter),
                };
                filled += 1;
            }
            // Keep the grid rectangular: pad short rows out to `cols`.
            row[filled..].fill(BLANK);
        });
        let _ = self.vt.call(&self.vt.rs_clean, &[f64::from(self.state)]);
        grid.default_fg = default_fg;
        grid.default_bg = default_bg;
        grid.cursor_col = self.term_u32(TERMINAL_DATA_CURSOR_X) as u16;
        grid.cursor_row = self.term_u32(TERMINAL_DATA_CURSOR_Y) as u16;
        grid.cursor_visible = self.term_u32(TERMINAL_DATA_CURSOR_VISIBLE) != 0;
        self.grid.replace(Some(grid.clone()));
        grid
    }

    /// [`Self::for_each_row`] over only the rows the engine marks dirty
    /// (every row when `all`), with each row's viewport y.
    fn for_each_dirty_row(&self, all: bool, mut row: impl FnMut(u16, u32)) {
        if all {
            let mut y = 0;
            self.for_each_row(|cells| {
                row(y, cells);
                y += 1;
            });
            return;
        }
        let vt = &*self.vt;
        let _ = self.rs_get(RENDER_STATE_DATA_ROW_ITERATOR, self.iter_slot);
        let iter = vt.r_u32(self.iter_slot);
        let next = [f64::from(iter), f64::from(self.scratch)];
        while vt.call(&vt.row_iter_next_dirty, &next) != 0.0 {
            let y = (vt.r_u32(self.scratch) & 0xffff) as u16;
            let args = [
                f64::from(iter),
                RENDER_STATE_ROW_DATA_CELLS,
                f64::from(self.cells_slot),
            ];
            let _ = vt.call(&vt.row_get, &args);
            row(y, vt.r_u32(self.cells_slot));
        }
    }

    /// `ghostty_render_state_get` of `tag` into `out`.
    fn rs_get(&self, tag: f64, out: u32) -> i32 {
        let vt = &*self.vt;
        vt.status(&vt.rs_get, &[f64::from(self.state), tag, f64::from(out)])
    }

    /// `ghostty_render_state_row_cells_get` of the current cell's `tag` into `out`.
    fn cells_get(&self, cells: u32, tag: f64, out: u32) -> i32 {
        let vt = &*self.vt;
        vt.status(&vt.cells_get, &[f64::from(cells), tag, f64::from(out)])
    }

    fn rs_u32(&self, tag: f64) -> u32 {
        let _ = self.rs_get(tag, self.scratch);
        self.vt.r_u32(self.scratch)
    }

    fn rs_color(&self, tag: f64) -> Option<Rgb> {
        (self.rs_get(tag, self.scratch) == GHOSTTY_SUCCESS).then(|| self.read_rgb(self.scratch))
    }

    fn cell_inverse(&self, cells: u32) -> bool {
        self.cells_get(cells, ROW_CELLS_DATA_STYLE, self.style_buf) == GHOSTTY_SUCCESS
            && self.vt.r_u8(self.style_buf + CELL_STYLE_FLAGS_OFFSET) & CELL_STYLE_FLAG_INVERSE != 0
    }

    fn cell_color(&self, cells: u32, tag: f64) -> Option<Rgb> {
        (self.cells_get(cells, tag, self.scratch) == GHOSTTY_SUCCESS)
            .then(|| self.read_rgb(self.scratch))
    }

    fn read_rgb(&self, ptr: u32) -> Rgb {
        let vt = &*self.vt;
        Rgb {
            r: vt.r_u8(ptr),
            g: vt.r_u8(ptr + 1),
            b: vt.r_u8(ptr + 2),
        }
    }
}
