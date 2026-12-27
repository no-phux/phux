mod adaptive;

use super::*;
use crate::predict::state::{PredictionState, PredictiveConfig};
use crate::predict::{key_named, key_text};
use phux_protocol::input::key::{ModSet, PhysicalKey};

/// Cells not listed are blank; values are full grapheme clusters.
fn row_reader<'a>(
    cells: &'a [((u16, u16), &'a str)],
) -> impl FnMut(u16, u16) -> Option<String> + 'a {
    move |r, c| {
        cells
            .iter()
            .find(|((rr, cc), _)| *rr == r && *cc == c)
            .map(|(_, s)| (*s).to_owned())
    }
}

enum K {
    T(&'static str),
    N(PhysicalKey),
}

struct Case {
    name: &'static str,
    start: Option<(u16, u16)>,
    keys: &'static [K],
    server_cursor: (u16, u16),
    cells: &'static [((u16, u16), &'static str)],
    /// (confirmed, contradicted, pending)
    stats: (usize, usize, usize),
    left: usize,
    cursor_after: Option<(u16, u16)>,
}

const FLAG: &str = "\u{1F1FA}\u{1F1F8}";
const FAMILY: &str = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
const ACCENTED: &str = "e\u{0301}";

#[test]
fn per_cell_match_game() {
    use K::{N, T};
    use PhysicalKey::{ArrowLeft, ArrowRight, Backspace, Enter};
    #[rustfmt::skip]
    let cases = [
        Case { name: "all confirmed drains and resyncs", start: None, keys: &[T("h"), T("i")], server_cursor: (0, 2), cells: &[((0, 0), "h"), ((0, 1), "i")], stats: (2, 0, 0), left: 0, cursor_after: Some((0, 2)) },
        // The predict-side cursor stays ahead while predictions remain.
        Case { name: "partial confirm keeps tail", start: None, keys: &[T("h"), T("e"), T("l"), T("l"), T("o")], server_cursor: (0, 2), cells: &[((0, 0), "h"), ((0, 1), "e")], stats: (2, 0, 3), left: 3, cursor_after: Some((0, 5)) },
        Case { name: "contradiction drops suffix", start: None, keys: &[T("a"), T("b"), T("c")], server_cursor: (0, 1), cells: &[((0, 0), "a"), ((0, 1), "X")], stats: (1, 2, 0), left: 0, cursor_after: Some((0, 1)) },
        Case { name: "pending preserves predict anchor", start: None, keys: &[T("a"), T("b"), T("c")], server_cursor: (0, 0), cells: &[], stats: (0, 0, 3), left: 3, cursor_after: Some((0, 3)) },
        Case { name: "empty queue resyncs", start: None, keys: &[], server_cursor: (9, 9), cells: &[], stats: (0, 0, 0), left: 0, cursor_after: Some((9, 9)) },
        // Multi-codepoint clusters compare whole, not by base scalar.
        Case { name: "flag", start: None, keys: &[T(FLAG)], server_cursor: (0, 2), cells: &[((0, 0), FLAG)], stats: (1, 0, 0), left: 0, cursor_after: Some((0, 2)) },
        Case { name: "zwj family", start: None, keys: &[T(FAMILY)], server_cursor: (0, 2), cells: &[((0, 0), FAMILY)], stats: (1, 0, 0), left: 0, cursor_after: Some((0, 2)) },
        Case { name: "combining mark", start: None, keys: &[T(ACCENTED)], server_cursor: (0, 1), cells: &[((0, 0), ACCENTED)], stats: (1, 0, 0), left: 0, cursor_after: Some((0, 1)) },
        Case { name: "bare base contradicts combining", start: None, keys: &[T(ACCENTED)], server_cursor: (0, 1), cells: &[((0, 0), "e")], stats: (0, 1, 0), left: 0, cursor_after: None },
        Case { name: "grapheme pending on blank", start: None, keys: &[T(FLAG)], server_cursor: (0, 0), cells: &[], stats: (0, 0, 1), left: 1, cursor_after: None },
        // A pending insert at the front blocks the backspace behind it.
        Case { name: "backspace behind pending insert", start: None, keys: &[T("a"), N(Backspace)], server_cursor: (0, 0), cells: &[], stats: (0, 0, 2), left: 2, cursor_after: None },
        Case { name: "backspace confirmed by blank", start: Some((0, 6)), keys: &[N(Backspace)], server_cursor: (0, 5), cells: &[], stats: (1, 0, 0), left: 0, cursor_after: None },
        Case { name: "backspace contradicted by glyph", start: Some((0, 6)), keys: &[N(Backspace)], server_cursor: (0, 6), cells: &[((0, 5), "q")], stats: (0, 1, 0), left: 0, cursor_after: None },
        Case { name: "newline confirmed by row advance", start: None, keys: &[T("h"), T("i"), N(Enter)], server_cursor: (1, 0), cells: &[((0, 0), "h"), ((0, 1), "i")], stats: (3, 0, 0), left: 0, cursor_after: Some((1, 0)) },
        Case { name: "newline contradicted when row stays", start: None, keys: &[T("h"), T("i"), N(Enter)], server_cursor: (0, 2), cells: &[((0, 0), "h"), ((0, 1), "i")], stats: (2, 1, 0), left: 0, cursor_after: Some((0, 2)) },
        Case { name: "left confirmed", start: Some((0, 5)), keys: &[N(ArrowLeft)], server_cursor: (0, 4), cells: &[], stats: (1, 0, 0), left: 0, cursor_after: Some((0, 4)) },
        Case { name: "left pending while server lags", start: Some((0, 5)), keys: &[N(ArrowLeft)], server_cursor: (0, 5), cells: &[], stats: (0, 0, 1), left: 1, cursor_after: Some((0, 4)) },
        Case { name: "left contradicted by row jump", start: Some((0, 5)), keys: &[N(ArrowLeft)], server_cursor: (1, 0), cells: &[], stats: (0, 1, 0), left: 0, cursor_after: None },
        Case { name: "right confirmed", start: Some((0, 3)), keys: &[N(ArrowRight)], server_cursor: (0, 4), cells: &[], stats: (1, 0, 0), left: 0, cursor_after: Some((0, 4)) },
        Case { name: "right pending while server lags", start: Some((0, 3)), keys: &[N(ArrowRight)], server_cursor: (0, 3), cells: &[], stats: (0, 0, 1), left: 1, cursor_after: Some((0, 4)) },
    ];
    for case in cases {
        let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
        if let Some((row, col)) = case.start {
            s.set_cursor(row, col);
        }
        for key in case.keys {
            let event = match key {
                T(text) => key_text(text),
                N(named) => key_named(*named, ModSet::empty()),
            };
            // Every cell is a known narrow glyph so arrows can predict.
            let outcome = s.predict_key_with_grid(&event, |_, _| Some('a'));
            assert_eq!(outcome, PredictionOutcome::Predicted, "{}", case.name);
        }
        let (row, col) = case.server_cursor;
        let summary = reconcile_terminal_output_per_cell(&mut s, row, col, row_reader(case.cells));
        let (confirmed, contradicted, pending) = case.stats;
        assert_eq!(
            summary,
            ReconcileStats {
                confirmed,
                contradicted,
                pending
            },
            "{}",
            case.name
        );
        assert_eq!(s.pending_len(), case.left, "{}", case.name);
        if let Some(cursor) = case.cursor_after {
            assert_eq!(s.cursor(), cursor, "{}", case.name);
        }
    }
}

use crate::predict::state::PredictionOutcome;

// -- adaptive tentative display ---

/// Type one char and reconcile against a cell the server painted
/// differently — a single contradicting per-cell pass driven entirely
/// through the production `reconcile_terminal_output_per_cell` path
/// (so `note_reconcile` is exercised by the real call site).
fn contradict_one_insert(s: &mut PredictionState) {
    // Re-arm and place the cursor, then predict an insert.
    s.set_cursor(0, 0);
    assert_eq!(
        s.predict_key_at(&key_text("h"), 0),
        PredictionOutcome::Predicted
    );
    // Server painted 'X' instead of 'h' → the insert is contradicted.
    let summary = reconcile_terminal_output_per_cell(s, 0, 1, row_reader(&[((0, 0), "X")]));
    assert_eq!(summary.contradicted, 1);
}

/// Type one char and reconcile against the cell the server confirmed —
/// a clean productive per-cell pass through the production path.
fn confirm_one_insert(s: &mut PredictionState) {
    s.set_cursor(0, 0);
    assert_eq!(
        s.predict_key_at(&key_text("h"), 0),
        PredictionOutcome::Predicted
    );
    let summary = reconcile_terminal_output_per_cell(s, 0, 1, row_reader(&[((0, 0), "h")]));
    assert_eq!(summary.confirmed, 1);
}

#[test]
fn tentative_then_clean_reconciles_lift_through_the_production_path() {
    // The lock lifts entirely through the production path: predicting
    // continues while tentative, so the server confirming two typed
    // characters is observable by note_reconcile and re-shows the
    // overlay. (Under the retired predict-suspend model this was
    // impossible — no predictions meant no confirms, ever.)
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    contradict_one_insert(&mut s);
    contradict_one_insert(&mut s);
    contradict_one_insert(&mut s);
    assert!(s.is_tentative());

    confirm_one_insert(&mut s);
    assert!(s.is_tentative(), "one clean pass is not enough");
    confirm_one_insert(&mut s);
    assert!(!s.is_tentative(), "two clean passes lift the lock");

    s.set_cursor(0, 0);
    s.predict_key_at(&key_text("a"), 0);
    assert!(s.should_display(0), "overlay displays again");
}

// -- ADR-0090: confirmation-gated alt-screen display, app by app ----

#[test]
fn alt_screen_echo_confirmation_unlocks_the_pending_suffix() {
    // An agent TUI / vim insert mode: the app echoes. The first
    // confirmed non-blank insert is the evidence; the still-pending
    // tail of the burst becomes displayable at once — the warm-up is
    // paid once per screen session, not per key.
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    s.set_alt_screen(true);
    s.set_cursor(5, 3);
    for (ch, t) in [("a", 100), ("b", 110), ("c", 120)] {
        assert_eq!(
            s.predict_key_at(&key_text(ch), t),
            PredictionOutcome::Predicted
        );
    }
    assert!(!s.should_display(130), "no evidence yet — hidden");
    // Server echoes 'a'; 'b' and 'c' still in flight.
    let summary = reconcile_terminal_output_per_cell(&mut s, 5, 4, row_reader(&[((5, 3), "a")]));
    assert_eq!(summary.confirmed, 1);
    assert_eq!(s.pending_len(), 2);
    assert!(s.should_display(150), "confirmed echo unlocks display");
    assert_eq!(s.displayable(150).count(), 2, "whole tail displayable");
}

#[test]
fn htop_style_silence_never_displays_and_still_reconciles() {
    // htop: keys act (sort order flips) but nothing echoes — the
    // anchor cells stay blank forever. Pending is not evidence.
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    s.set_alt_screen(true);
    s.set_cursor(3, 7);
    for (ch, t) in [("j", 100), ("j", 110), ("k", 120)] {
        s.predict_key_at(&key_text(ch), t);
    }
    for now in [130, 500, 5_000] {
        assert!(!s.should_display(now), "silence must never display");
    }
    let summary = reconcile_terminal_output_per_cell(&mut s, 3, 7, row_reader(&[]));
    assert_eq!(summary.pending, 3, "blank cells leave the queue pending");
    assert!(!s.should_display(5_000));
}

#[test]
fn less_style_blank_confirms_never_earn_evidence() {
    // less: space pages down; the predicted " " matches a blank cell
    // without any echo happening. It must not unlock display for what
    // follows.
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    s.set_alt_screen(true);
    s.set_cursor(0, 0);
    s.predict_key_at(&key_text(" "), 100);
    let summary = reconcile_terminal_output_per_cell(&mut s, 0, 1, row_reader(&[((0, 0), " ")]));
    assert_eq!(summary.confirmed, 1, "blank confirmed and drained");
    assert!(!s.echo_confirmed(), "blank confirm is not evidence");
    s.predict_key_at(&key_text("q"), 200);
    assert!(!s.should_display(210), "still no evidence — still hidden");
}

#[test]
fn vim_contradiction_relocks_the_earned_latch() {
    // vim insert mode earned the latch; the app then diverges (left
    // insert mode, prompt redrew) — display re-locks and must be
    // re-earned before anything shows again.
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    s.set_alt_screen(true);
    s.set_cursor(0, 0);
    s.predict_key_at(&key_text("a"), 100);
    reconcile_terminal_output_per_cell(&mut s, 0, 1, row_reader(&[((0, 0), "a")]));
    assert!(s.echo_confirmed(), "evidence earned");
    s.predict_key_at(&key_text("b"), 200);
    assert!(s.should_display(210));
    reconcile_terminal_output_per_cell(&mut s, 0, 1, row_reader(&[((0, 1), "X")]));
    assert!(!s.echo_confirmed(), "contradiction killed the evidence");
    s.predict_key_at(&key_text("c"), 300);
    assert!(!s.should_display(310), "re-earn evidence after divergence");
}
