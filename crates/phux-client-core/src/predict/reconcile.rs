//! Reconciliation — confirm, contradict, or keep predictions when
//! authoritative state arrives.
//!
//! [`reconcile_terminal_output_per_cell_at`] walks the prediction queue from
//! the front, reads each prediction's target cell, and partitions it into
//! **confirmed** (drop: the server painted exactly the guess), **pending**
//! (keep: not echoed yet), and **contradicted** (drop it and the whole
//! suffix: the server diverged).
//!
//! ## Confirmation rules
//!
//! | `PredictionKind` | Confirmed when | Pending when | Contradicted when |
//! |---|---|---|---|
//! | `Insert` | cell grapheme cluster == `text` | cell is blank (no grapheme or `" "`) | cell has any other grapheme |
//! | `BackspaceEol` | cell is blank | cell is blank | cell has any grapheme |
//! | `Newline` | `cursor.row > pred.row` | never (instantaneous) | `cursor.row <= pred.row` |
//! | `CursorLeft` / `CursorRight` | `cursor == (pred.row, pred.col)` | cursor is still on `pred.row` and (Left: `cursor.col > pred.col`, Right: `cursor.col < pred.col`) — server hasn't caught up | otherwise |
//!
//! A blank cell confirms `BackspaceEol`: without snapshotting prior contents
//! "pending" and "confirmed" are indistinguishable.

use super::state::{PredictionKind, PredictionState};

/// Summary of a reconcile pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReconcileStats {
    /// Predictions whose cell matched the authoritative grapheme.
    pub confirmed: usize,
    /// Predictions whose cell contradicted the prediction (and all
    /// subsequent predictions, which were dropped as a suffix).
    pub contradicted: usize,
    /// Predictions kept because the server has not yet echoed the cell.
    pub pending: usize,
}

/// Per-cell match reconcile. Walks the prediction queue against the
/// authoritative cell grid (read via the `read_cell` closure) and the
/// fresh cursor position.
///
/// `read_cell(row, col)` returns the cell's full grapheme cluster (so
/// multi-codepoint inserts can confirm), or `None` when blank.
///
/// The cursor estimate resyncs to `(cursor_row, cursor_col)` only when the
/// queue drains; otherwise it stays ahead so later inserts queue correctly.
#[cfg(test)]
pub(super) fn reconcile_terminal_output_per_cell<F>(
    state: &mut PredictionState,
    cursor_row: u16,
    cursor_col: u16,
    read_cell: F,
) -> ReconcileStats
where
    F: FnMut(u16, u16) -> Option<String>,
{
    reconcile_terminal_output_per_cell_at(state, cursor_row, cursor_col, 0, read_cell)
}

/// Timestamped per-cell reconcile.
///
/// This is the production entry point for hosts with a monotonic clock. The
/// same clock origin must be used for `now_ms` and the `*_at` prediction call
/// that stamped each queued guess. Confirmed non-blank inserts feed the
/// predictor's smoothed echo RTT; blank inserts, other prediction kinds,
/// missing clocks, and contradictions never do.
pub fn reconcile_terminal_output_per_cell_at<F>(
    state: &mut PredictionState,
    cursor_row: u16,
    cursor_col: u16,
    now_ms: u64,
    mut read_cell: F,
) -> ReconcileStats
where
    F: FnMut(u16, u16) -> Option<String>,
{
    let mut summary = ReconcileStats::default();

    loop {
        let row;
        let col;
        let kind;
        let predicted;
        let queued_at_ms;
        {
            let Some(front) = state.front() else {
                break;
            };
            row = front.row;
            col = front.col;
            kind = front.kind;
            // Clone the predicted cluster so the `read_cell` closure (which
            // mutably borrows the grid) can run without holding `front`.
            predicted = front.text.clone();
            queued_at_ms = front.queued_at_ms;
        }

        let verdict = classify_prediction(
            kind,
            (row, col),
            &predicted,
            (cursor_row, cursor_col),
            state,
            &mut read_cell,
        );

        match verdict {
            Verdict::Confirmed => {
                summary.confirmed += 1;
                // Only a non-blank insert is echo evidence: a
                // blank cell also "confirms" in non-echoing apps.
                if kind == PredictionKind::Insert && predicted != " " {
                    state.confirm_echo_at(queued_at_ms, now_ms);
                }
                let _ = state.pop_front();
            }
            Verdict::Pending => {
                summary.pending = state.pending_len();
                break;
            }
            Verdict::Contradicted => {
                // Drop this and every subsequent prediction: the server
                // diverged from our guess, so the suffix is suspect.
                summary.contradicted = state.pending_len();
                state.clear();
                break;
            }
        }
    }

    // Only resync the cursor estimate if we drained the queue. Otherwise
    // the predict-side cursor is *intentionally* ahead — leave it.
    if state.pending_len() == 0 {
        state.set_cursor(cursor_row, cursor_col);
    }

    // Contradicting runs hide the overlay; clean passes lift the lock.
    // Prediction keeps running while tentative: a confirm is the only
    // re-arm signal.
    state.note_reconcile(summary);

    summary
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Confirmed,
    Pending,
    Contradicted,
}

fn classify_prediction<F>(
    kind: PredictionKind,
    (row, col): (u16, u16),
    predicted: &str,
    (cursor_row, cursor_col): (u16, u16),
    state: &PredictionState,
    read_cell: &mut F,
) -> Verdict
where
    F: FnMut(u16, u16) -> Option<String>,
{
    match kind {
        PredictionKind::Insert => {
            let actual = read_cell(row, col);
            classify_insert(predicted, actual.as_deref(), row, col, state)
        }
        PredictionKind::BackspaceEol => {
            let actual = read_cell(row, col);
            classify_backspace(actual.as_deref(), row, col, state)
        }
        PredictionKind::Newline => classify_newline(row, cursor_row),
        PredictionKind::CursorLeft => classify_cursor_left(row, col, cursor_row, cursor_col, state),
        PredictionKind::CursorRight => {
            classify_cursor_right(row, col, cursor_row, cursor_col, state)
        }
    }
}

/// Whether a later queued `Insert` at `(row, col)` predicted writing non-blank
/// `actual` (e.g. Backspace + replacement char processed in one server output
/// frame). Blank `" "` is excluded so an un-echoed blank cell never confirms a
/// non-blank insert.
fn suffix_inserts_at(state: &PredictionState, row: u16, col: u16, actual: &str) -> bool {
    actual != " "
        && state.pending().skip(1).any(|p| {
            p.kind == PredictionKind::Insert && p.row == row && p.col == col && p.text == actual
        })
}

fn classify_insert(
    predicted: &str,
    actual: Option<&str>,
    row: u16,
    col: u16,
    state: &PredictionState,
) -> Verdict {
    match actual {
        Some(c) if c == predicted => Verdict::Confirmed,
        Some(c) if suffix_inserts_at(state, row, col, c) => Verdict::Confirmed,
        Some(" ") | None => Verdict::Pending,
        Some(_) => Verdict::Contradicted,
    }
}

fn classify_backspace(
    actual: Option<&str>,
    row: u16,
    col: u16,
    state: &PredictionState,
) -> Verdict {
    match actual {
        Some(" ") | None => Verdict::Confirmed,
        Some(c) if suffix_inserts_at(state, row, col, c) => Verdict::Confirmed,
        Some(_) => Verdict::Contradicted,
    }
}

const fn classify_newline(pred_row: u16, cursor_row: u16) -> Verdict {
    if cursor_row > pred_row {
        Verdict::Confirmed
    } else {
        Verdict::Contradicted
    }
}

/// Whether a later queued prediction explains the server cursor moving past
/// `(pred_row, pred_col)` in the direction of `motion` (e.g. a coalesced
/// second arrow, backspace, insert, or Enter processed in the same frame).
fn suffix_explains_cursor(
    state: &PredictionState,
    motion: PredictionKind,
    pred_row: u16,
    cursor_row: u16,
    cursor_col: u16,
) -> bool {
    state.pending().skip(1).any(|p| {
        if cursor_row > pred_row {
            return p.kind == PredictionKind::Newline && p.row >= pred_row;
        }
        if cursor_row != pred_row || p.row != pred_row {
            return false;
        }
        match (motion, p.kind) {
            (
                PredictionKind::CursorLeft,
                PredictionKind::CursorLeft | PredictionKind::BackspaceEol,
            ) => p.col <= cursor_col,
            (PredictionKind::CursorRight, PredictionKind::CursorRight) => p.col >= cursor_col,
            (PredictionKind::CursorRight, PredictionKind::Insert) => {
                p.col.saturating_add(u16::from(p.width)) >= cursor_col
            }
            _ => false,
        }
    })
}

/// Reconcile a [`PredictionKind::CursorLeft`] prediction. Confirmed when the authoritative
/// cursor matches the predicted target, or when a subsequent queued prediction explains
/// why the cursor moved further in the same output burst. Pending when the cursor is
/// still on the same row and to the *right* of the predicted target
/// (server has not yet processed the motion). Otherwise contradicted.
fn classify_cursor_left(
    pred_row: u16,
    pred_col: u16,
    cursor_row: u16,
    cursor_col: u16,
    state: &PredictionState,
) -> Verdict {
    if cursor_row == pred_row && cursor_col == pred_col {
        Verdict::Confirmed
    } else if cursor_row == pred_row && cursor_col > pred_col {
        Verdict::Pending
    } else if suffix_explains_cursor(
        state,
        PredictionKind::CursorLeft,
        pred_row,
        cursor_row,
        cursor_col,
    ) {
        Verdict::Confirmed
    } else {
        Verdict::Contradicted
    }
}

/// Reconcile a [`PredictionKind::CursorRight`] prediction. Symmetric to
/// [`classify_cursor_left`] — pending when the authoritative cursor is
/// still left of where we predicted on the same row.
fn classify_cursor_right(
    pred_row: u16,
    pred_col: u16,
    cursor_row: u16,
    cursor_col: u16,
    state: &PredictionState,
) -> Verdict {
    if cursor_row == pred_row && cursor_col == pred_col {
        Verdict::Confirmed
    } else if cursor_row == pred_row && cursor_col < pred_col {
        Verdict::Pending
    } else if suffix_explains_cursor(
        state,
        PredictionKind::CursorRight,
        pred_row,
        cursor_row,
        cursor_col,
    ) {
        Verdict::Confirmed
    } else {
        Verdict::Contradicted
    }
}

#[cfg(test)]
mod tests;
