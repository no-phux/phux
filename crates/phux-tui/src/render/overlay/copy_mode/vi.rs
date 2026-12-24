//! Vi keys for copy mode, following tmux's `copy-mode-vi`. Word, line-end,
//! text-object and bracket motions need the pane's text, so the overlay asks
//! with a [`CopyMotionRequest`] and the dispatcher hands the visible rows to
//! [`CopyModeOverlay::apply_copy_motion`], which resolves them with
//! [`phux_client_core::motion`].

use phux_protocol::input::key::{KeyEvent, ModSet, PhysicalKey};

use phux_client_core::motion::{
    RowMotion, matching_bracket, paragraph_object, row_motion_target, word_object,
};

use super::{CopyModeOverlay, PinnedAnchor};
#[cfg(feature = "line2")]
use crate::render::overlay::OverlayState;
use crate::render::overlay::{
    CopyRequest, OverlayCommand, ScreenSelectionPoint, SelectionGrab, SelectionMode,
};

/// A scroll far enough to reach either end of any scrollback.
pub(crate) const FAR: isize = i32::MAX as isize;

/// A move that depends on the pane's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CopyMotion {
    /// `w b e $ ^`, within the cursor's row.
    Row(RowMotion),
    /// `iw`, or `aw` when `true`.
    Word(bool),
    /// `ip`, or `ap` when `true`.
    Paragraph(bool),
    /// `%`: the bracket matching the first one at or after the cursor.
    Bracket,
}

/// Half of a vi command, waiting for the event that completes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pending {
    /// `i`, or `a` when `true`: the next key names the text object.
    TextObject(bool),
    /// `C-y`/`C-e` scrolled: the next viewport report moves the cursor
    /// with its text.
    Scroll,
}

/// A [`CopyMotion`] the overlay asks the dispatcher to resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CopyMotionRequest {
    /// The move to make.
    pub(crate) motion: CopyMotion,
    /// The pane's width in cells.
    pub(crate) pane_cols: u16,
    /// The pane's height in rows.
    pub(crate) pane_rows: u16,
}

/// `h j k l` as the arrow keys they stand for; every other key unchanged.
pub(super) const fn arrow_alias(key: PhysicalKey) -> PhysicalKey {
    match key {
        PhysicalKey::H => PhysicalKey::ArrowLeft,
        PhysicalKey::J => PhysicalKey::ArrowDown,
        PhysicalKey::K => PhysicalKey::ArrowUp,
        PhysicalKey::L => PhysicalKey::ArrowRight,
        other => other,
    }
}

impl CopyModeOverlay {
    /// Whether anything beyond the cell under the cursor is selected.
    pub(super) const fn has_selection(&self) -> bool {
        self.selecting || self.anchor_row != self.cursor_row || self.anchor_col != self.cursor_col
    }

    /// Pin the selection's anchor to its terminal cell, so it stays put
    /// while the viewport scrolls under a keyboard selection. A no-op until
    /// the dispatcher has reported where the viewport is.
    pub(super) fn pin_anchor(&mut self) {
        if self.pinned_anchor.is_some() {
            return;
        }
        if let Some(top) = self.screen_top {
            self.pinned_anchor = Some(PinnedAnchor {
                screen: ScreenSelectionPoint {
                    col: self.anchor_col,
                    row: top.saturating_add(u32::from(self.anchor_row)),
                },
                viewport_row: i32::from(self.anchor_row),
            });
        }
    }

    /// Drop the selection: the anchor rejoins the cursor.
    pub(super) const fn collapse(&mut self) {
        self.anchor_row = self.cursor_row;
        self.anchor_col = self.cursor_col;
        self.pinned_anchor = None;
    }

    /// Close any selection and drop it, leaving the cursor and viewport
    /// where they are (Esc with a selection, `clear-selection`).
    pub(super) const fn clear_selection(&mut self) {
        self.selecting = false;
        self.mode = SelectionMode::Char;
        self.collapse();
    }

    /// The pane was drawn anew: what was on one row is `by` rows further, or
    /// with `None` nowhere that can be told, and nothing stays selected.
    #[cfg(feature = "line2")]
    pub(super) fn rows_moved(&mut self, by: Option<i64>) {
        if let Some(search) = self.search.as_mut() {
            search.rows_moved(by);
        }
        let Some(by) = by else {
            self.screen_top = None;
            self.clear_selection();
            return;
        };
        let moved = |row: u32| {
            let row = i64::from(row).saturating_add(by).max(0);
            u32::try_from(row).unwrap_or(u32::MAX)
        };
        self.screen_top = self.screen_top.map(moved);
        if let Some(pinned) = self.pinned_anchor.as_mut() {
            pinned.screen.row = moved(pinned.screen.row);
        }
    }

    /// The dispatcher's report of the full-screen row now on viewport row 0:
    /// a pinned anchor moves on screen by exactly what the viewport scrolled.
    pub(super) fn viewport_top_changed(&mut self, screen_top: u32) {
        let moved = self
            .screen_top
            .replace(screen_top)
            .map(|old| i64::from(old) - i64::from(screen_top));
        if let Some(pinned) = self.pinned_anchor.as_mut() {
            let row = i64::from(pinned.screen.row) - i64::from(screen_top);
            pinned.viewport_row =
                i32::try_from(row).unwrap_or(if row < 0 { i32::MIN } else { i32::MAX });
        }
        // `C-y`/`C-e` keep the cursor on its text, as far as the screen allows.
        if self
            .pending
            .take_if(|pending| *pending == Pending::Scroll)
            .is_some()
            && let Some(moved) = moved
        {
            let row = (i64::from(self.cursor_row) + moved).max(0);
            self.place_cursor(
                u16::try_from(row).unwrap_or(u16::MAX),
                self.cursor_col,
                false,
            );
        }
    }

    /// `v`, `V`, `C-v`: start selecting in `mode` from the cursor, switch an
    /// open selection to `mode`, or (the same key again) drop it.
    fn toggle_select(&mut self, mode: SelectionMode) {
        if self.selecting && self.mode == mode {
            self.clear_selection();
            return;
        }
        if !self.selecting {
            self.collapse();
            self.pin_anchor();
        }
        self.selecting = true;
        self.mode = mode;
    }

    const fn motion(&self, motion: CopyMotion) -> OverlayCommand {
        OverlayCommand::Motion(CopyMotionRequest {
            motion,
            pane_cols: self.pane_cols,
            pane_rows: self.pane_rows,
        })
    }

    const fn row_motion(&self, motion: RowMotion) -> OverlayCommand {
        self.motion(CopyMotion::Row(motion))
    }

    /// Resolve a [`CopyMotion`] against the pane's visible `rows` (one
    /// codepoint per cell, `0` for an empty cell).
    // ponytail: paragraphs and `%` see only the rows on screen; read
    // history here if a paragraph or bracket pair outgrows the viewport.
    pub(in crate::render::overlay) fn apply_copy_motion(
        &mut self,
        motion: CopyMotion,
        rows: &[Vec<u32>],
    ) {
        let (row, col) = (self.cursor_row, self.cursor_col);
        let cells = rows.get(usize::from(row)).map_or(&[][..], Vec::as_slice);
        let to_row = |row: usize| u16::try_from(row).unwrap_or(u16::MAX);
        match motion {
            CopyMotion::Row(motion) => {
                self.place_cursor(row, row_motion_target(cells, col, motion), false);
            }
            CopyMotion::Word(around) => {
                let (start, end) = word_object(cells, col, around);
                self.select_object((row, start), (row, end));
            }
            CopyMotion::Paragraph(around) => {
                let (start, end) = paragraph_object(rows, usize::from(row), around);
                self.mode = SelectionMode::Line;
                self.select_object((to_row(start), 0), (to_row(end), col));
            }
            CopyMotion::Bracket => {
                if let Some((to, at)) = matching_bracket(rows, usize::from(row), usize::from(col)) {
                    self.place_cursor(to_row(to), to_row(at), false);
                }
            }
        }
    }

    /// Select from `start` to `end`, re-pinning the anchor on its new cell.
    fn select_object(&mut self, (start_row, start_col): (u16, u16), end: (u16, u16)) {
        self.anchor_row = start_row;
        self.anchor_col = start_col;
        self.pinned_anchor = None;
        self.pin_anchor();
        self.place_cursor(end.0, end.1, true);
    }

    /// `y`/`Y`: copy, then leave copy mode, or with `copy-mode-stay` drop
    /// the selection and stay.
    const fn yank(&mut self, req: CopyRequest) -> OverlayCommand {
        if !self.stay_after_yank {
            return OverlayCommand::Copy(req);
        }
        self.clear_selection();
        OverlayCommand::CopyAndStay(req)
    }

    /// The vi keys that are not plain cursor steps; `None` leaves the key to
    /// the rest of copy-mode.
    pub(super) fn handle_vi_key(&mut self, key: &KeyEvent) -> Option<OverlayCommand> {
        let shift = key.mods.contains(ModSet::SHIFT);
        let bottom = self.pane_rows.saturating_sub(1);
        let half = (self.page_scroll_delta() / 2).max(1);
        // `i` or `a` waiting for its object (`w`, `p`); any other key drops it.
        let object = match self.pending.take() {
            Some(Pending::TextObject(around)) => Some(around),
            _ => None,
        };
        if key.mods.contains(ModSet::CTRL) {
            return Some(match key.key {
                PhysicalKey::Y | PhysicalKey::E => {
                    self.pending = Some(Pending::Scroll);
                    OverlayCommand::ScrollViewport(if key.key == PhysicalKey::Y { -1 } else { 1 })
                }
                PhysicalKey::U => OverlayCommand::ScrollViewport(-half),
                PhysicalKey::D => OverlayCommand::ScrollViewport(half),
                PhysicalKey::B => OverlayCommand::ScrollViewport(-self.page_scroll_delta()),
                PhysicalKey::F => OverlayCommand::ScrollViewport(self.page_scroll_delta()),
                PhysicalKey::V => {
                    self.toggle_select(SelectionMode::Rect);
                    OverlayCommand::Stay
                }
                // A control chord is never a plain letter.
                _ => OverlayCommand::Stay,
            });
        }
        match key.text.as_deref() {
            Some("$") => return Some(self.row_motion(RowMotion::LineEnd)),
            Some("^") => return Some(self.row_motion(RowMotion::FirstNonBlank)),
            Some("%") => return Some(self.motion(CopyMotion::Bracket)),
            Some("0") => {
                self.place_cursor(self.cursor_row, 0, false);
                return Some(OverlayCommand::Stay);
            }
            _ => {}
        }
        if let Some(around) = object
            && !shift
        {
            match key.key {
                PhysicalKey::W => return Some(self.motion(CopyMotion::Word(around))),
                PhysicalKey::P => return Some(self.motion(CopyMotion::Paragraph(around))),
                _ => {}
            }
        }
        Some(match key.key {
            // `i`, `a` after `v`: the text object the next key names.
            PhysicalKey::I | PhysicalKey::A if self.selecting && !shift => {
                self.pending = Some(Pending::TextObject(key.key == PhysicalKey::A));
                OverlayCommand::Stay
            }
            PhysicalKey::W => self.row_motion(RowMotion::WordForward),
            PhysicalKey::B => self.row_motion(RowMotion::WordBack),
            PhysicalKey::E => self.row_motion(RowMotion::WordEnd),
            // `g` the oldest line, `G` the newest.
            PhysicalKey::G => {
                let (row, far) = if shift { (bottom, FAR) } else { (0, -FAR) };
                self.place_cursor(row, 0, false);
                OverlayCommand::ScrollViewport(far)
            }
            // `H` `M` `L`: the top, middle, and bottom row on screen.
            PhysicalKey::H | PhysicalKey::M | PhysicalKey::L if shift => {
                let row = match key.key {
                    PhysicalKey::H => 0,
                    PhysicalKey::M => bottom / 2,
                    _ => bottom,
                };
                self.place_cursor(row, self.cursor_col, false);
                OverlayCommand::Stay
            }
            PhysicalKey::V => {
                self.toggle_select(if shift {
                    SelectionMode::Line
                } else {
                    SelectionMode::Char
                });
                OverlayCommand::Stay
            }
            // `Y` copies the logical line; `y` the selection, or with none
            // open the word under the cursor.
            PhysicalKey::Y if shift => {
                self.yank(self.copy_request_with(SelectionGrab::LineSemantic))
            }
            PhysicalKey::Y if self.has_selection() => self.yank(self.copy_request()),
            PhysicalKey::Y => self.yank(self.copy_request_with(SelectionGrab::Word)),
            PhysicalKey::Q => OverlayCommand::Dismiss,
            _ => return None,
        })
    }
}

#[cfg(feature = "line2")]
impl OverlayState {
    /// Tell copy mode that its pane was drawn anew, with every row `by`
    /// further than before, or with `None` in another shape.
    pub(crate) fn move_copy_rows(&mut self, by: Option<i64>) {
        if let Some(top) = self.top_mut::<CopyModeOverlay>() {
            top.rows_moved(by);
        }
    }
}

#[cfg(test)]
mod tests;
