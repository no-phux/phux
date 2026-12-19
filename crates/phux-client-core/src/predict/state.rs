//! Prediction state: the queue of in-flight predictions and the policy for
//! which keystrokes are safe to predict. Predictions are cursor-anchored: a
//! cursor estimate walks one column per insert or backspace, so consecutive
//! predictions stack into a run.

use std::collections::VecDeque;

use super::reconcile::ReconcileStats;

/// Per-client knob for predictive echo (off by default).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PredictiveConfig {
    pub enabled: bool,
}

impl PredictiveConfig {
    /// Convenience constructor — predictive echo on.
    #[must_use]
    pub const fn enabled() -> Self {
        Self { enabled: true }
    }

    /// Convenience constructor — predictive echo off (the default).
    #[must_use]
    pub const fn disabled() -> Self {
        Self { enabled: false }
    }
}

/// One in-flight prediction: a visual edit guessed from a keystroke sent
/// upstream but not yet confirmed by server output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prediction {
    /// Row of the cell, 0-indexed from the top of the viewport.
    pub row: u16,
    /// Column of the cell, 0-indexed; for cursor motions, the target
    /// column after the motion.
    pub col: u16,
    /// The grapheme cluster the cell should display; `" "` for backspace
    /// and a placeholder space for cursor motions (which paint nothing).
    pub text: String,
    /// Cell width of [`Self::text`]; `0` when no cell is painted.
    pub width: u8,
    /// Kind of prediction; selects the reconcile rule.
    pub kind: PredictionKind,
    /// Caller-supplied monotonic milliseconds when queued (`0` from the
    /// timeless entry points); feeds [`PredictionState::should_display`].
    pub queued_at_ms: u64,
}

/// What the prediction modelled; see the `reconcile` module's match table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PredictionKind {
    /// A printable grapheme cluster.
    Insert,
    /// A backspace at end-of-line: cursor back one column, blank the cell.
    BackspaceEol,
    /// Enter after typing on the current row: cursor to `(row+1, 0)`.
    Newline,
    /// Left arrow over a known cell on the current line.
    CursorLeft,
    /// Right arrow over a known cell on the current line.
    CursorRight,
}

/// What [`PredictionState::predict_key`] decided about a key event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PredictionOutcome {
    /// The key was predicted; the new prediction is at `queue.back()`.
    Predicted,
    /// The key is outside the safe set; it still travels upstream.
    Skipped,
    /// Predictive echo is disabled by config.
    Disabled,
}

/// The client-side prediction state: [`Self::predict_key`] enqueues on the
/// keystroke path; `super::reconcile_terminal_output_per_cell` confirms
/// or drops on the server-output path.
#[derive(Debug, Default)]
#[allow(clippy::struct_excessive_bools, reason = "four independent latches")]
pub struct PredictionState {
    cfg: PredictiveConfig,
    /// FIFO of pending predictions, in issue order.
    pending: VecDeque<Prediction>,
    /// Estimated server cursor after every pending prediction applies.
    cursor_row: u16,
    cursor_col: u16,
    /// Viewport size in cells; the last column is never predicted (wrap).
    cols: u16,
    rows: u16,
    /// Where the user's typed input began on this row (the first insert's
    /// column); erasure never goes below it. `None` = unknown: a single
    /// backspace is still predicted, Ctrl-U is refused.
    prompt_boundary: Option<(u16, u16)>,
    /// Predicting is a no-op until [`Self::set_cursor`] re-arms it.
    suspended: bool,
    /// Consecutive contradicting passes; survives clear/suspend.
    contradiction_streak: u32,
    /// Consecutive clean passes since turning tentative; survives
    /// clear/suspend.
    clean_confirm_streak: u32,
    /// Display lock after a contradiction run. Predicting
    /// continues so a confirm can lift it.
    tentative: bool,
    /// On the alternate screen Enter suspends.
    alt_screen: bool,
    /// A non-blank insert confirmed since the last screen switch, main-screen
    /// Enter, contradiction or resync; unlocks display.
    echo_confirmed: bool,
    /// Smoothed queue-to-confirm time for non-blank insert predictions, in
    /// milliseconds. This is a link property, so screen switches, clears,
    /// resizes, and contradictions deliberately preserve it.
    srtt_ms: Option<u64>,
}

/// Consecutive contradicting passes that turn the state tentative.
const BACKOFF_THRESHOLD: u32 = 3;

/// Consecutive clean passes that lift the tentative lock.
const REARM_THRESHOLD: u32 = 2;

/// Floor on how long an unconfirmed front prediction stays visible.
const DISPLAY_TTL_MS: u64 = 1_000;

/// Maximum SRTT-derived display lifetime. This bounds a stale or sensitive
/// prediction even on a pathological link.
const DISPLAY_TTL_CAP_MS: u64 = 5_000;

/// RFC 6298's smoothing gain denominator: alpha is one eighth (`0.125`).
const SRTT_GAIN_DENOMINATOR: u64 = 8;

impl PredictionState {
    /// New state with predictive echo configured per `cfg` and an
    /// initial viewport of `cols × rows`.
    #[must_use]
    pub const fn new(cfg: PredictiveConfig, cols: u16, rows: u16) -> Self {
        Self {
            cfg,
            pending: VecDeque::new(),
            cursor_row: 0,
            cursor_col: 0,
            cols,
            rows,
            prompt_boundary: None,
            suspended: false,
            contradiction_streak: 0,
            clean_confirm_streak: 0,
            tentative: false,
            alt_screen: false,
            echo_confirmed: false,
            srtt_ms: None,
        }
    }

    /// Drop the queue and suspend prediction until the next
    /// [`Self::set_cursor`]; used when re-anchoring to a pane whose cursor
    /// is unknown, so no ghost is echoed at `(0, 0)`.
    pub fn suspend(&mut self) {
        self.pending.clear();
        self.prompt_boundary = None;
        self.suspended = true;
    }

    /// Whether prediction is currently suspended (see [`Self::suspend`]).
    #[must_use]
    pub const fn is_suspended(&self) -> bool {
        self.suspended
    }

    #[must_use]
    pub const fn is_enabled(&self) -> bool {
        self.cfg.enabled
    }

    /// Update the viewport. Drops the queue, the prompt anchor and the echo
    /// evidence, all anchored to the old geometry.
    pub fn set_viewport(&mut self, cols: u16, rows: u16) {
        self.cols = cols;
        self.rows = rows;
        self.pending.clear();
        self.cursor_row = self.cursor_row.min(rows.saturating_sub(1));
        self.cursor_col = self.cursor_col.min(cols.saturating_sub(1));
        self.prompt_boundary = None;
        self.echo_confirmed = false;
    }

    /// Record which screen is active; a transition drops the queue, the
    /// prompt anchor and the echo evidence.
    pub fn set_alt_screen(&mut self, alt: bool) {
        if alt == self.alt_screen {
            return;
        }
        self.alt_screen = alt;
        self.pending.clear();
        self.prompt_boundary = None;
        self.echo_confirmed = false;
    }

    /// Re-anchor the cursor estimate from authoritative state and re-arm a
    /// suspended predictor. The tentative lock is untouched: it lifts only
    /// through `Self::note_reconcile`.
    pub fn set_cursor(&mut self, row: u16, col: u16) {
        let new_row = row.min(self.rows.saturating_sub(1));
        // The prompt anchor survives a same-row resync; a row change is a
        // new input context.
        if self
            .prompt_boundary
            .is_some_and(|(brow, _)| brow != new_row)
        {
            self.prompt_boundary = None;
        }
        self.cursor_row = new_row;
        self.cursor_col = col.min(self.cols.saturating_sub(1));
        self.suspended = false;
    }

    /// Feed one reconcile pass into the tentative-display heuristic:
    /// three consecutive passes with any
    /// contradiction turn the state tentative; two
    /// consecutive clean passes (confirms, no contradiction) lift it.
    /// Pending-only passes move neither streak.
    pub(crate) fn note_reconcile(&mut self, stats: ReconcileStats) {
        if stats.contradicted > 0 {
            self.contradiction_streak = self.contradiction_streak.saturating_add(1);
            self.clean_confirm_streak = 0;
            if self.contradiction_streak >= BACKOFF_THRESHOLD {
                self.enter_tentative();
            }
        } else if stats.confirmed > 0 {
            // Clean productive pass.
            self.contradiction_streak = 0;
            self.clean_confirm_streak = self.clean_confirm_streak.saturating_add(1);
            if self.tentative && self.clean_confirm_streak >= REARM_THRESHOLD {
                // Typing normalized — lift the lock and display again.
                self.tentative = false;
                self.clean_confirm_streak = 0;
            }
        }
    }

    /// Drop queued ghosts and hide the overlay; predicting continues.
    fn enter_tentative(&mut self) {
        self.pending.clear();
        self.prompt_boundary = None;
        self.tentative = true;
        // Start counting clean passes afresh for the re-arm decision.
        self.clean_confirm_streak = 0;
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) const fn is_tentative(&self) -> bool {
        self.tentative
    }

    /// Number of predictions waiting for confirmation.
    #[must_use]
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    /// Current cursor estimate `(row, col)`.
    #[must_use]
    pub const fn cursor(&self) -> (u16, u16) {
        (self.cursor_row, self.cursor_col)
    }

    /// The whole pending queue; renderers use [`Self::displayable`].
    pub fn pending(&self) -> impl Iterator<Item = &Prediction> {
        self.pending.iter()
    }

    /// The predictions the renderer may paint now: all of them when
    /// [`Self::should_display`], else none.
    pub fn displayable(&self, now_ms: u64) -> impl Iterator<Item = &Prediction> {
        let show = self.should_display(now_ms);
        self.pending.iter().filter(move |_| show)
    }

    /// Whether the overlay should be presented: not while
    /// tentative, not without echo evidence since the last line, and
    /// not once the front guess outlives `Self::display_ttl_ms`.
    #[must_use]
    pub fn should_display(&self, now_ms: u64) -> bool {
        let Some(front) = self.pending.front() else {
            return false;
        };
        if self.tentative {
            return false;
        }
        // Both screens wait for proof the program echoes: a password prompt
        // never does, so its keys are never drawn.
        if !self.echo_confirmed {
            return false;
        }
        now_ms.saturating_sub(front.queued_at_ms) <= self.display_ttl_ms()
    }

    /// Display lifetime derived from twice the smoothed echo RTT, clamped to
    /// the 1-second safety floor and 5-second ghost bound.
    #[must_use]
    pub(crate) fn display_ttl_ms(&self) -> u64 {
        self.srtt_ms.map_or(DISPLAY_TTL_MS, |srtt| {
            srtt.saturating_mul(2)
                .clamp(DISPLAY_TTL_MS, DISPLAY_TTL_CAP_MS)
        })
    }

    /// Whether the app has proven it echoes.
    #[must_use]
    pub const fn echo_confirmed(&self) -> bool {
        self.echo_confirmed
    }

    /// A submitted line starts a new input context, which may be a password
    /// prompt: guesses wait for fresh echo evidence. Pending guesses stay.
    pub const fn forget_echo(&mut self) {
        self.echo_confirmed = false;
    }

    /// Record echo evidence: a non-blank insert was confirmed.
    pub const fn confirm_echo(&mut self) {
        self.echo_confirmed = true;
    }

    /// Record one non-blank insert confirmation at a caller-supplied
    /// monotonic time. Missing clocks (`queued_at_ms == 0`) and clocks that
    /// moved backwards are ignored.
    pub(crate) fn confirm_echo_at(&mut self, queued_at_ms: u64, now_ms: u64) {
        self.confirm_echo();
        if queued_at_ms == 0 || now_ms < queued_at_ms {
            return;
        }
        let sample = now_ms - queued_at_ms;
        self.srtt_ms = Some(self.srtt_ms.map_or(sample, |srtt| {
            if sample >= srtt {
                srtt + (sample - srtt) / SRTT_GAIN_DENOMINATOR
            } else {
                srtt - (srtt - sample) / SRTT_GAIN_DENOMINATOR
            }
        }));
    }

    /// Drop every pending prediction, the prompt anchor derived from them,
    /// and the echo evidence (callers also clear on resync).
    pub fn clear(&mut self) {
        self.pending.clear();
        self.prompt_boundary = None;
        self.echo_confirmed = false;
    }

    pub(crate) fn pop_front(&mut self) -> Option<Prediction> {
        self.pending.pop_front()
    }

    pub(crate) fn front(&self) -> Option<&Prediction> {
        self.pending.front()
    }
}

mod keys;

#[cfg(test)]
mod tests;
