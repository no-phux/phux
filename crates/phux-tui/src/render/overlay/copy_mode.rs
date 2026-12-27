//! Copy-mode overlay: keyboard and mouse selection over the live pane
//! (ADR-0030).
//!
//! On commit the dispatcher resolves the pane-local rectangle against the
//! pane's engine and writes OSC 52. Vi keys live in `vi`. Search hits are kept
//! in document rows so they stay put while the viewport scrolls.

use phux_protocol::input::key::{KeyEvent, PhysicalKey};
use phux_protocol::input::mouse::{MouseAction, MouseButton, MouseEvent};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::line_edit::LineEdit;
use super::{
    CopyRequest, OverlayCommand, RenderOverlay, ScreenSelectionPoint, SelectionGrab, SelectionMode,
    SelectionRect,
};

mod click;
mod keys;
mod search;
mod vi;

pub(in crate::render::overlay) use click::ClickRecord;
pub(crate) use keys::set_copy_mode_keys;
use search::SearchState;
pub(crate) use search::{CopySearchRequest, CopySearchResult, CopySearchView};
pub(crate) use vi::{CopyMotion, CopyMotionRequest, FAR};

const WHEEL_SCROLL_LINES: isize = 3;

fn quantize_mouse_cell(value: f64, max: u16) -> u16 {
    if !value.is_finite() {
        return 0;
    }
    super::pointer_cell(value).min(max.saturating_sub(1))
}

/// A normalized (start <= end) two-corner cell range.
#[derive(Debug, Clone, Copy)]
struct CellRange {
    start_row: u16,
    start_col: u16,
    end_row: u16,
    end_col: u16,
}

impl CellRange {
    fn from_points(cursor_row: u16, cursor_col: u16, end_row: u16, end_col: u16) -> Self {
        if (cursor_row, cursor_col) <= (end_row, end_col) {
            Self {
                start_row: cursor_row,
                start_col: cursor_col,
                end_row,
                end_col,
            }
        } else {
            Self {
                start_row: end_row,
                start_col: end_col,
                end_row: cursor_row,
                end_col: cursor_col,
            }
        }
    }
}

/// A selection anchor pinned to its terminal cell, so it stays put while
/// the viewport scrolls under the selection.
#[derive(Debug, Clone, Copy)]
struct PinnedAnchor {
    /// The anchor cell in full-screen coordinates.
    screen: ScreenSelectionPoint,
    /// Where the anchor currently appears in the viewport: signed, so a
    /// wheel-scrolled drag keeps it off screen and only the painted
    /// highlight clamps.
    viewport_row: i32,
}

/// Copy-mode overlay state.
#[derive(Debug)]
pub(crate) struct CopyModeOverlay {
    /// Current cursor position (row, col) in pane-local coords.
    pub(crate) cursor_row: u16,
    /// Column position of cursor in pane-local coords.
    pub(crate) cursor_col: u16,
    /// Anchor point where selection started.
    pub(crate) anchor_row: u16,
    /// Column position where selection started.
    pub(crate) anchor_col: u16,
    /// Selection mode (char, line, rect).
    pub(crate) mode: SelectionMode,
    /// Pane columns, used to clamp cursor movement.
    pub(crate) pane_cols: u16,
    /// Number of rows in the pane.
    pub(crate) pane_rows: u16,
    /// Whether a left-button drag is actively extending the selection.
    selecting_with_mouse: bool,
    /// The first clicked cell (from the dispatcher, which has the engine)
    /// or a keyboard selection's pinned anchor.
    pinned_anchor: Option<PinnedAnchor>,
    /// The search being typed after `/` or `?` (`true` for `?`).
    search_input: Option<(LineEdit, bool)>,
    /// The last committed search, repeated by `n`/`N`.
    search: Option<SearchState>,
    /// What a release without a drag copies: the word or line under a
    /// double- or triple-click (Ghostty). `None` dismisses, as a single
    /// click does.
    click_grab: Option<SelectionGrab>,
    /// A vi selection (`v`, `V`, `C-v`) is open: every cursor move extends it.
    selecting: bool,
    /// The full-screen row on viewport row 0, as the dispatcher last
    /// reported it; `None` until it has.
    screen_top: Option<u32>,
    /// What the next key or viewport report completes.
    pending: Option<vi::Pending>,
    /// `copy-mode-stay`: `y` copies without leaving.
    stay_after_yank: bool,
}

impl CopyModeOverlay {
    /// A copy-mode overlay with its cursor (clamped) at the given position.
    #[must_use]
    pub(crate) fn new(cursor_row: u16, cursor_col: u16, pane_cols: u16, pane_rows: u16) -> Self {
        // Clamp cursor to valid range
        let cursor_row = cursor_row.min(pane_rows.saturating_sub(1));
        let cursor_col = cursor_col.min(pane_cols.saturating_sub(1));

        Self {
            cursor_row,
            cursor_col,
            anchor_row: cursor_row,
            anchor_col: cursor_col,
            mode: SelectionMode::Char,
            pane_cols,
            pane_rows,
            selecting_with_mouse: false,
            pinned_anchor: None,
            search_input: None,
            search: None,
            click_grab: None,
            selecting: false,
            screen_top: None,
            pending: None,
            stay_after_yank: keys::stay_after_yank(),
        }
    }

    /// Record the stable terminal cell under a mouse press.
    pub(crate) fn set_mouse_anchor_screen(&mut self, anchor: ScreenSelectionPoint) {
        self.pinned_anchor = Some(PinnedAnchor {
            screen: anchor,
            viewport_row: i32::from(self.anchor_row),
        });
    }

    /// Make a release without a drag copy `grab` at the pressed cell (the
    /// dispatcher counts clicks: two grab the word, three the line).
    pub(crate) const fn set_click_grab(&mut self, grab: Option<SelectionGrab>) {
        self.click_grab = grab;
    }

    /// Advance the selection mode `Char -> Line -> Rect -> Char` (the
    /// in-overlay `Tab` key).
    pub(crate) const fn cycle_mode(&mut self) {
        self.mode = match self.mode {
            SelectionMode::Char => SelectionMode::Line,
            SelectionMode::Line => SelectionMode::Rect,
            SelectionMode::Rect => SelectionMode::Char,
        };
    }

    fn set_cursor_from_mouse(&mut self, mouse: &MouseEvent) {
        self.cursor_row = quantize_mouse_cell(mouse.y, self.pane_rows);
        self.cursor_col = quantize_mouse_cell(mouse.x, self.pane_cols);
    }

    /// Get the current normalized selection range.
    fn selection_range(&self) -> CellRange {
        CellRange::from_points(
            self.anchor_row,
            self.anchor_col,
            self.cursor_row,
            self.cursor_col,
        )
    }

    /// The visible part of a mouse selection (presentation only).
    fn visible_selection_range(&self) -> CellRange {
        let max_row = self.pane_rows.saturating_sub(1);
        // An anchor scrolled off screen selects through the viewport's edge.
        let (anchor_row, anchor_col) = match self.pinned_anchor.map(|pinned| pinned.viewport_row) {
            None => (self.anchor_row, self.anchor_col),
            Some(row) if row < 0 => (0, 0),
            Some(row) if row > i32::from(max_row) => (max_row, self.pane_cols.saturating_sub(1)),
            Some(row) => (u16::try_from(row).unwrap_or_default(), self.anchor_col),
        };
        CellRange::from_points(anchor_row, anchor_col, self.cursor_row, self.cursor_col)
    }

    fn apply_selection_mode(&self, range: CellRange) -> CellRange {
        if self.mode == SelectionMode::Line {
            CellRange {
                start_row: range.start_row,
                start_col: 0,
                end_row: range.end_row,
                end_col: self.pane_cols.saturating_sub(1),
            }
        } else {
            range
        }
    }

    /// The range adjusted for the mode: `Line` spans whole visible rows. Both
    /// the highlight and the copy request resolve through here.
    fn effective_range(&self) -> CellRange {
        self.apply_selection_mode(self.selection_range())
    }

    /// The range used only to paint the viewport-local highlight.
    fn visible_effective_range(&self) -> CellRange {
        self.apply_selection_mode(self.visible_selection_range())
    }

    /// Keep the painted mouse anchor on its terminal cell as the viewport
    /// scrolls (scrolling up moves it down on screen).
    fn scroll_mouse_anchor(&mut self, delta: isize) {
        if !self.selecting_with_mouse {
            return;
        }
        let Some(pinned) = self.pinned_anchor.as_mut() else {
            return;
        };
        let delta = i32::try_from(delta).unwrap_or_else(|_| {
            if delta.is_negative() {
                i32::MIN
            } else {
                i32::MAX
            }
        });
        pinned.viewport_row = pinned.viewport_row.saturating_sub(delta);
    }

    /// Move cursor by a delta, clamping to pane bounds, leaving the anchor.
    #[cfg(test)]
    fn move_cursor(&mut self, delta_row: i16, delta_col: i16) {
        let max_row = self.pane_rows.saturating_sub(1);
        let max_col = self.pane_cols.saturating_sub(1);

        self.cursor_row = self
            .cursor_row
            .saturating_add_signed(delta_row)
            .min(max_row);
        self.cursor_col = self
            .cursor_col
            .saturating_add_signed(delta_col)
            .min(max_col);
    }

    fn move_cursor_key(&mut self, delta_row: i16, delta_col: i16, extend_selection: bool) {
        let row = self.cursor_row.saturating_add_signed(delta_row);
        let col = self.cursor_col.saturating_add_signed(delta_col);
        self.place_cursor(row, col, extend_selection);
    }

    /// Put the cursor on `(row, col)`, clamped. The move extends the
    /// selection when asked or while a vi selection is open; otherwise the
    /// selection collapses onto the cursor.
    fn place_cursor(&mut self, row: u16, col: u16, extend_selection: bool) {
        let extend = extend_selection || self.selecting;
        if extend {
            self.pin_anchor();
        }
        self.cursor_row = row.min(self.pane_rows.saturating_sub(1));
        self.cursor_col = col.min(self.pane_cols.saturating_sub(1));
        if !extend {
            self.collapse();
        }
    }

    fn page_scroll_delta(&self) -> isize {
        let rows = u32::from(self.pane_rows.saturating_sub(1).max(1));
        isize::try_from(rows).unwrap_or(1)
    }

    /// The copy request for the current two-corner selection.
    fn copy_request(&self) -> CopyRequest {
        self.copy_request_with(SelectionGrab::Rect)
    }

    /// A copy request tagged with `grab`; engine-derived grabs resolve at the
    /// cursor, the rectangle keeps the highlight coherent.
    fn copy_request_with(&self, grab: SelectionGrab) -> CopyRequest {
        let range = self.effective_range();
        let mut anchor = self.pinned_anchor.map(|pinned| pinned.screen);
        let mut cursor_col = self.cursor_col;
        // A pinned anchor and the cursor are the two corners; a line
        // selection widens each to its own end of the row.
        if grab == SelectionGrab::Rect
            && self.mode == SelectionMode::Line
            && let Some(point) = anchor.as_mut()
        {
            let anchor_first = self
                .pinned_anchor
                .is_none_or(|pinned| pinned.viewport_row <= i32::from(self.cursor_row));
            let max_col = self.pane_cols.saturating_sub(1);
            (point.col, cursor_col) = if anchor_first {
                (0, max_col)
            } else {
                (max_col, 0)
            };
        }
        CopyRequest {
            start_row: range.start_row,
            start_col: range.start_col,
            end_row: range.end_row,
            end_col: range.end_col,
            mouse_anchor_screen: anchor,
            rectangle: self.mode == SelectionMode::Rect,
            cursor_row: self.cursor_row,
            cursor_col,
            grab,
        }
    }
}

impl CopyModeOverlay {
    /// Learn the full-screen row now on the pane's viewport row 0.
    pub(super) fn set_copy_viewport_top(&mut self, screen_top: u32) {
        self.viewport_top_changed(screen_top);
    }

    /// The selection in pane-local cells.
    pub(super) fn copy_selection(&self) -> SelectionRect {
        // Same mode-adjusted range the copy request uses.
        let range = self.visible_effective_range();
        SelectionRect::from_range(
            range.start_row,
            range.start_col,
            range.end_row,
            range.end_col,
            self.mode,
        )
    }
}

impl RenderOverlay for CopyModeOverlay {
    /// Paints nothing: copy-mode is a highlight over the live pane, which the
    /// driver repaints via [`Self::copy_selection`].
    fn render(&self, _area: Rect, _buf: &mut Buffer) {}

    /// Adopt the pane's new size and clamp both corners into it. Copy-mode
    /// survives a resize (dropping it would discard the selection), but stale
    /// dimensions would leave a corner off the grid (copying nothing) or the
    /// new area unreachable.
    fn on_viewport_resize(&mut self, pane_cols: u16, pane_rows: u16) {
        self.pane_cols = pane_cols;
        self.pane_rows = pane_rows;
        let max_row = self.pane_rows.saturating_sub(1);
        let max_col = self.pane_cols.saturating_sub(1);
        self.cursor_row = self.cursor_row.min(max_row);
        self.cursor_col = self.cursor_col.min(max_col);
        self.anchor_row = self.anchor_row.min(max_row);
        self.anchor_col = self.anchor_col.min(max_col);
    }

    /// A paste lands in the open search line; otherwise copy-mode ignores it.
    fn handle_paste(&mut self, text: &str) {
        if let Some((edit, _)) = self.search_input.as_mut() {
            edit.insert(text);
        }
    }

    fn handle_key(&mut self, key: &KeyEvent) -> OverlayCommand {
        use phux_protocol::input::key::{KeyAction, ModSet};

        if key.action != KeyAction::Press {
            return OverlayCommand::Stay;
        }

        if self.search_input.is_some() {
            return self.handle_search_key(key);
        }
        // A key of yours stands for a built-in one; a search query is typed as is.
        let yours = keys::remap(key);
        let key = match &yours {
            Some(keys::Yours::Key(yours)) => yours,
            Some(keys::Yours::ClearSelection) => {
                self.clear_selection();
                return OverlayCommand::Stay;
            }
            None => key,
        };
        match key.text.as_deref() {
            Some("/") => {
                self.search_input = Some((LineEdit::default(), false));
                return OverlayCommand::Stay;
            }
            Some("?") => {
                self.search_input = Some((LineEdit::default(), true));
                return OverlayCommand::Stay;
            }
            _ => {}
        }

        if let Some(command) = self.handle_vi_key(key) {
            return command;
        }
        let shift = key.mods.contains(ModSet::SHIFT);

        match vi::arrow_alias(key.key) {
            // `n` repeats the last search, `N` reverses it (vi, tmux).
            PhysicalKey::N => self.repeat_search(shift),
            // Arrows move the cursor (shift extends); at the top or bottom
            // edge they scroll the viewport instead.
            PhysicalKey::ArrowUp => {
                if self.cursor_row == 0 {
                    OverlayCommand::ScrollViewport(-1)
                } else {
                    self.move_cursor_key(-1, 0, shift);
                    OverlayCommand::Stay
                }
            }
            PhysicalKey::ArrowDown => {
                if self.cursor_row == self.pane_rows.saturating_sub(1) {
                    OverlayCommand::ScrollViewport(1)
                } else {
                    self.move_cursor_key(1, 0, shift);
                    OverlayCommand::Stay
                }
            }
            PhysicalKey::ArrowLeft => {
                self.move_cursor_key(0, -1, shift);
                OverlayCommand::Stay
            }
            PhysicalKey::ArrowRight => {
                self.move_cursor_key(0, 1, shift);
                OverlayCommand::Stay
            }
            // Tab cycles the selection mode (the overlay captures every key,
            // so the cycle cannot be a global binding).
            PhysicalKey::Tab => {
                self.cycle_mode();
                OverlayCommand::Stay
            }
            PhysicalKey::PageUp | PhysicalKey::NumpadPageUp => {
                OverlayCommand::ScrollViewport(-self.page_scroll_delta())
            }
            PhysicalKey::PageDown | PhysicalKey::NumpadPageDown => {
                OverlayCommand::ScrollViewport(self.page_scroll_delta())
            }
            // Engine-derived grabs copy and exit at the cursor: `A` all,
            // `]` command output (`y` word and `Y` line are vi keys).
            PhysicalKey::A if shift => {
                OverlayCommand::Copy(self.copy_request_with(SelectionGrab::All))
            }
            PhysicalKey::BracketRight => {
                OverlayCommand::Copy(self.copy_request_with(SelectionGrab::Output))
            }
            // Enter copies the two-corner selection and exits, tmux-style.
            PhysicalKey::Enter => OverlayCommand::Copy(self.copy_request()),
            // Esc drops a selection first, as in vi and tmux; then it leaves.
            PhysicalKey::Escape if self.has_selection() => {
                self.clear_selection();
                OverlayCommand::Stay
            }
            PhysicalKey::Escape => OverlayCommand::Dismiss,
            _ => OverlayCommand::Stay,
        }
    }

    fn handle_mouse(&mut self, mouse: &MouseEvent) -> OverlayCommand {
        match (mouse.action, mouse.button) {
            (MouseAction::Press, MouseButton::Four) => {
                self.scroll_mouse_anchor(-WHEEL_SCROLL_LINES);
                OverlayCommand::ScrollViewport(-WHEEL_SCROLL_LINES)
            }
            (MouseAction::Press, MouseButton::Five) => {
                self.scroll_mouse_anchor(WHEEL_SCROLL_LINES);
                OverlayCommand::ScrollViewport(WHEEL_SCROLL_LINES)
            }
            (MouseAction::Press, MouseButton::Left) => {
                self.set_cursor_from_mouse(mouse);
                self.anchor_row = self.cursor_row;
                self.anchor_col = self.cursor_col;
                if let Some(pinned) = self.pinned_anchor.as_mut() {
                    pinned.viewport_row = i32::from(self.anchor_row);
                }
                self.selecting_with_mouse = true;
                OverlayCommand::Stay
            }
            (MouseAction::Motion, MouseButton::Left) if self.selecting_with_mouse => {
                self.set_cursor_from_mouse(mouse);
                OverlayCommand::Stay
            }
            (MouseAction::Release, MouseButton::Left) if self.selecting_with_mouse => {
                self.set_cursor_from_mouse(mouse);
                self.selecting_with_mouse = false;
                if self.anchor_row == self.cursor_row && self.anchor_col == self.cursor_col {
                    // A repeated click copies its word or line; a single
                    // click exits so a mouse-initiated entry cannot trap the
                    // keyboard.
                    self.click_grab.map_or(OverlayCommand::Dismiss, |grab| {
                        OverlayCommand::Copy(self.copy_request_with(grab))
                    })
                } else {
                    OverlayCommand::Copy(self.copy_request())
                }
            }
            _ => OverlayCommand::Stay,
        }
    }
}

#[cfg(test)]
mod tests;
