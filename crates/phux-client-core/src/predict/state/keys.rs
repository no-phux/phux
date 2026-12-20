//! Keystroke prediction rules for [`PredictionState`].

use phux_protocol::input::key::{KeyEvent, ModSet, PhysicalKey};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::{Prediction, PredictionKind, PredictionOutcome, PredictionState};

impl PredictionState {
    /// Try to predict the visual effect of `event`.
    ///
    /// Predicted: exactly one grapheme cluster of width 1 or 2 with no
    /// Ctrl/Alt/Super (Shift is fine); Backspace past column 0; Enter past
    /// column 0 above the last row; bare Ctrl-U with a known prompt
    /// boundary. Arrows need the grid ([`Self::predict_key_with_grid_at`]) and
    /// are skipped here. Timeless (`now_ms = 0`).
    pub fn predict_key(&mut self, event: &KeyEvent) -> PredictionOutcome {
        self.predict_key_with_grid_at(event, 0, |_, _| None)
    }

    /// [`Self::predict_key`] with a caller-supplied monotonic clock.
    pub fn predict_key_at(&mut self, event: &KeyEvent, now_ms: u64) -> PredictionOutcome {
        self.predict_key_with_grid_at(event, now_ms, |_, _| None)
    }

    /// [`Self::predict_key`] with a read closure into the authoritative
    /// grid, consulted only for the width of the glyph an arrow steps over.
    #[cfg(test)]
    pub(crate) fn predict_key_with_grid<F>(
        &mut self,
        event: &KeyEvent,
        read_cell: F,
    ) -> PredictionOutcome
    where
        F: FnMut(u16, u16) -> Option<char>,
    {
        self.predict_key_with_grid_at(event, 0, read_cell)
    }

    /// [`Self::predict_key`] with a grid read and a caller-supplied monotonic
    /// clock.
    pub fn predict_key_with_grid_at<F>(
        &mut self,
        event: &KeyEvent,
        now_ms: u64,
        mut read_cell: F,
    ) -> PredictionOutcome
    where
        F: FnMut(u16, u16) -> Option<char>,
    {
        if let Some(outcome) = self.reject_unpredictable_context(event) {
            return outcome;
        }
        // Ctrl-U is the one CTRL chord predicted, so it precedes the
        // modifier reject.
        if event.key == PhysicalKey::U && event.mods == ModSet::CTRL {
            return self.predict_kill_to_boundary(now_ms);
        }
        // SHIFT is already baked into `text`.
        let blocking_mods = ModSet::CTRL | ModSet::ALT | ModSet::SUPER;
        if event.mods.intersects(blocking_mods) {
            return PredictionOutcome::Skipped;
        }

        if event.key == PhysicalKey::Backspace {
            return self.predict_backspace_eol(&mut read_cell, now_ms);
        }
        if event.key == PhysicalKey::Enter {
            return self.predict_enter_unless_alt_screen(now_ms);
        }
        if event.key == PhysicalKey::ArrowLeft {
            return self.predict_arrow_left(&mut read_cell, now_ms);
        }
        if event.key == PhysicalKey::ArrowRight {
            return self.predict_arrow_right(&mut read_cell, now_ms);
        }
        self.predict_printable_cluster(event, now_ms)
    }

    /// `Some(outcome)` when no key can be predicted in this context.
    fn reject_unpredictable_context(&mut self, event: &KeyEvent) -> Option<PredictionOutcome> {
        if !self.cfg.enabled {
            return Some(PredictionOutcome::Disabled);
        }

        if !matches!(event.action, phux_protocol::input::key::KeyAction::Press) {
            return Some(PredictionOutcome::Skipped);
        }
        // Alt-screen mode-changing input (Esc, chords, arrows) kills the
        // echo evidence and the burst, even while suspended.
        if self.alt_screen && is_mode_changing_input(event) {
            self.suspend();
            self.echo_confirmed = false;
            return Some(PredictionOutcome::Skipped);
        }

        if self.suspended {
            return Some(PredictionOutcome::Skipped);
        }
        None
    }

    /// On the alternate screen Enter submits rather than feeds a line, so
    /// suspend instead; the echo latch survives. On the main screen the next
    /// line may be a password prompt, so the latch drops.
    fn predict_enter_unless_alt_screen(&mut self, now_ms: u64) -> PredictionOutcome {
        if self.alt_screen {
            self.suspend();
            return PredictionOutcome::Skipped;
        }
        self.forget_echo();
        self.predict_enter(now_ms)
    }

    /// Printable insert; a payload of more than one grapheme cluster is
    /// paste-like and skipped.
    fn predict_printable_cluster(&mut self, event: &KeyEvent, now_ms: u64) -> PredictionOutcome {
        let Some(text) = event.text.as_deref() else {
            return PredictionOutcome::Skipped;
        };
        let mut clusters = text.graphemes(true);
        let (Some(cluster), None) = (clusters.next(), clusters.next()) else {
            // Empty `text`, or more than one grapheme cluster (paste-like).
            return PredictionOutcome::Skipped;
        };
        if !is_safe_predictable_cluster(cluster) {
            return PredictionOutcome::Skipped;
        }
        let Some(width) = cluster_width(cluster) else {
            return PredictionOutcome::Skipped;
        };
        self.predict_insert(cluster, width, now_ms)
    }

    /// Predict Enter as a jump to `(row+1, 0)`; skipped at column 0 and on
    /// the last row (scroll is not modelled).
    fn predict_enter(&mut self, now_ms: u64) -> PredictionOutcome {
        if self.cursor_col == 0 {
            return PredictionOutcome::Skipped;
        }
        if self.rows == 0 || self.cursor_row.saturating_add(1) >= self.rows {
            return PredictionOutcome::Skipped;
        }
        let pred_row = self.cursor_row;
        self.pending.push_back(Prediction {
            row: pred_row,
            col: self.cursor_col,
            text: "\n".to_owned(),
            width: 0,
            kind: PredictionKind::Newline,
            queued_at_ms: now_ms,
        });
        // A new line is a new input context.
        self.cursor_row = self.cursor_row.saturating_add(1);
        self.cursor_col = 0;
        self.prompt_boundary = None;
        PredictionOutcome::Predicted
    }

    fn predict_insert(&mut self, cluster: &str, width: u8, now_ms: u64) -> PredictionOutcome {
        if self.cols == 0 || self.rows == 0 || self.cursor_row >= self.rows {
            return PredictionOutcome::Skipped;
        }
        // Never predict at the rightmost column: wrap behavior is unknown.
        let advance = u16::from(width);
        if advance == 0 {
            return PredictionOutcome::Skipped;
        }
        let end_col = self.cursor_col.saturating_add(advance);
        if end_col >= self.cols {
            return PredictionOutcome::Skipped;
        }
        // The first insert on a row marks where typed input begins.
        if self
            .prompt_boundary
            .is_none_or(|(brow, _)| brow != self.cursor_row)
        {
            self.prompt_boundary = Some((self.cursor_row, self.cursor_col));
        }
        self.pending.push_back(Prediction {
            row: self.cursor_row,
            col: self.cursor_col,
            text: cluster.to_owned(),
            width,
            kind: PredictionKind::Insert,
            queued_at_ms: now_ms,
        });
        self.cursor_col = end_col;
        PredictionOutcome::Predicted
    }

    fn predict_backspace_eol<F>(&mut self, read_cell: &mut F, now_ms: u64) -> PredictionOutcome
    where
        F: FnMut(u16, u16) -> Option<char>,
    {
        // Backspace at column 0 may wrap or no-op depending on the shell.
        if self.cursor_col == 0 {
            return PredictionOutcome::Skipped;
        }
        if self.rows == 0 || self.cursor_row >= self.rows {
            return PredictionOutcome::Skipped;
        }
        let erase_width: u16 = self.erased_glyph_width(read_cell);
        if self.cursor_col < erase_width {
            return PredictionOutcome::Skipped;
        }
        let new_col = self.cursor_col - erase_width;
        // Never erase at or below a known prompt boundary.
        if let Some((brow, bcol)) = self.prompt_boundary
            && brow == self.cursor_row
            && new_col < bcol
        {
            return PredictionOutcome::Skipped;
        }
        let mut col = self.cursor_col;
        while col > new_col {
            col -= 1;
            self.pending.push_back(Prediction {
                row: self.cursor_row,
                col,
                text: " ".to_owned(),
                width: 1,
                kind: PredictionKind::BackspaceEol,
                queued_at_ms: now_ms,
            });
        }
        self.cursor_col = new_col;
        PredictionOutcome::Predicted
    }

    /// Cell width of the glyph immediately left of the estimated cursor:
    /// consults an unconfirmed insert ending here first, then the authoritative
    /// grid cell, defaulting to 1 when unknown.
    fn erased_glyph_width<F>(&self, read_cell: &mut F) -> u16
    where
        F: FnMut(u16, u16) -> Option<char>,
    {
        let probe_col = self.cursor_col - 1;
        if let Some(p) = self.pending.iter().rev().find(|p| {
            p.row == self.cursor_row
                && matches!(
                    p.kind,
                    PredictionKind::Insert | PredictionKind::BackspaceEol
                )
                && p.col <= probe_col
                && probe_col < p.col.saturating_add(u16::from(p.width))
        }) {
            if p.kind == PredictionKind::Insert && p.width == 2 {
                return 2;
            }
            return 1;
        }
        if let Some(ch) = read_cell(self.cursor_row, probe_col)
            && grapheme_width(ch) == Some(2)
        {
            return 2;
        }
        1
    }

    /// Predict Ctrl-U as erasing the typed run from the cursor down to the
    /// known prompt boundary; refused when the boundary is unknown or
    /// nothing was typed. Reconcile drops any cell the server disagrees with.
    fn predict_kill_to_boundary(&mut self, now_ms: u64) -> PredictionOutcome {
        if self.rows == 0 || self.cursor_row >= self.rows {
            return PredictionOutcome::Skipped;
        }
        let Some((brow, bcol)) = self.prompt_boundary else {
            return PredictionOutcome::Skipped;
        };
        if brow != self.cursor_row || self.cursor_col <= bcol {
            return PredictionOutcome::Skipped;
        }

        let mut col = self.cursor_col;
        while col > bcol {
            col -= 1;
            self.pending.push_back(Prediction {
                row: self.cursor_row,
                col,
                text: " ".to_owned(),
                width: 1,
                kind: PredictionKind::BackspaceEol,
                queued_at_ms: now_ms,
            });
        }
        self.cursor_col = bcol;
        PredictionOutcome::Predicted
    }

    /// Predict a left arrow over a known glyph by its width; skipped over
    /// a blank cell (no anchor) or at column 0.
    fn predict_arrow_left<F>(&mut self, read_cell: &mut F, now_ms: u64) -> PredictionOutcome
    where
        F: FnMut(u16, u16) -> Option<char>,
    {
        if self.cursor_col == 0 {
            return PredictionOutcome::Skipped;
        }
        if self.rows == 0 || self.cursor_row >= self.rows {
            return PredictionOutcome::Skipped;
        }
        let probe_col = self.cursor_col - 1;
        let Some(ch) = read_cell(self.cursor_row, probe_col) else {
            return PredictionOutcome::Skipped;
        };
        let Some(width) = grapheme_width(ch) else {
            return PredictionOutcome::Skipped;
        };
        let advance = u16::from(width);
        if advance == 0 {
            return PredictionOutcome::Skipped;
        }
        // A wide glyph's tail is at `probe_col`; land on its base.
        let new_col = if advance == 1 {
            probe_col
        } else if self.cursor_col >= advance {
            self.cursor_col - advance
        } else {
            return PredictionOutcome::Skipped;
        };
        self.pending.push_back(Prediction {
            row: self.cursor_row,
            col: new_col,
            text: " ".to_owned(),
            width: 0,
            kind: PredictionKind::CursorLeft,
            queued_at_ms: now_ms,
        });
        self.cursor_col = new_col;
        PredictionOutcome::Predicted
    }

    /// Predict a right arrow over a known glyph by its width; skipped over
    /// a blank cell or when landing at or past the rightmost column.
    fn predict_arrow_right<F>(&mut self, read_cell: &mut F, now_ms: u64) -> PredictionOutcome
    where
        F: FnMut(u16, u16) -> Option<char>,
    {
        if self.cols == 0 || self.cursor_col >= self.cols {
            return PredictionOutcome::Skipped;
        }
        if self.rows == 0 || self.cursor_row >= self.rows {
            return PredictionOutcome::Skipped;
        }
        let Some(ch) = read_cell(self.cursor_row, self.cursor_col) else {
            return PredictionOutcome::Skipped;
        };
        let Some(width) = grapheme_width(ch) else {
            return PredictionOutcome::Skipped;
        };
        let advance = u16::from(width);
        if advance == 0 {
            return PredictionOutcome::Skipped;
        }
        let new_col = self.cursor_col.saturating_add(advance);

        if new_col >= self.cols {
            return PredictionOutcome::Skipped;
        }
        self.pending.push_back(Prediction {
            row: self.cursor_row,
            col: new_col,
            text: " ".to_owned(),
            width: 0,
            kind: PredictionKind::CursorRight,
            queued_at_ms: now_ms,
        });
        self.cursor_col = new_col;
        PredictionOutcome::Predicted
    }
}

/// Whether an alternate-screen key could move the app out of the echoing
/// state: Esc, modifier chords, and named keys. Backspace and
/// Enter have their own policies; printable text never is.
fn is_mode_changing_input(event: &KeyEvent) -> bool {
    if matches!(event.key, PhysicalKey::Backspace | PhysicalKey::Enter) {
        return false;
    }
    if event
        .mods
        .intersects(ModSet::CTRL | ModSet::ALT | ModSet::SUPER)
    {
        return true;
    }
    match event.text.as_deref() {
        None | Some("") => true,
        Some(text) => text.chars().next().is_some_and(char::is_control),
    }
}

/// ASCII control codes and DEL may or may not echo depending on `stty`.
const fn is_safe_predictable(ch: char) -> bool {
    let c = ch as u32;
    c >= 0x20 && c != 0x7F
}

/// Cell width (1 or 2) of the single scalar an arrow steps over; `None`
/// for non-printable or zero-width scalars.
fn grapheme_width(ch: char) -> Option<u8> {
    let w = UnicodeWidthChar::width(ch)?;
    if w == 0 {
        return None;
    }
    Some(u8::try_from(w.min(2)).unwrap_or(1))
}

/// Whether a cluster's first scalar is safe to predict.
fn is_safe_predictable_cluster(cluster: &str) -> bool {
    cluster.chars().next().is_some_and(is_safe_predictable)
}

/// Display width of a whole grapheme cluster, capped at 2 (the terminal
/// renders wider clusters as one wide cell); `None` when zero.
fn cluster_width(cluster: &str) -> Option<u8> {
    let w = UnicodeWidthStr::width(cluster);
    if w == 0 {
        return None;
    }
    Some(u8::try_from(w.min(2)).unwrap_or(1))
}
