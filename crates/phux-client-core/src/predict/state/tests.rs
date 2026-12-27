mod alt_screen;

use super::*;
use crate::predict::{key_named, key_text};
use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};

#[test]
fn disabled_config_skips_all_predictions() {
    let mut s = PredictionState::new(PredictiveConfig::disabled(), 80, 24);
    let r = s.predict_key_at(&key_text("a"), 0);
    assert_eq!(r, PredictionOutcome::Disabled);
    assert_eq!(s.pending_len(), 0);
}

#[test]
fn suspended_predict_key_is_a_no_op_until_set_cursor_rearms() {
    // Split-ghost guard: a keystroke before the new pane's cursor is
    // known must not echo at (0, 0).
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    assert_eq!(
        s.predict_key_at(&key_text("a"), 0),
        PredictionOutcome::Predicted
    );
    s.suspend();
    assert_eq!(s.pending_len(), 0, "suspend clears the queue");
    assert!(s.suspended);
    assert_eq!(
        s.predict_key_at(&key_text("a"), 0),
        PredictionOutcome::Skipped
    );
    assert_eq!(s.pending_len(), 0, "suspended: nothing queued, no ghost");

    // An authoritative cursor sync re-arms prediction.
    s.set_cursor(3, 5);
    assert!(!s.suspended);
    assert_eq!(
        s.predict_key_at(&key_text("a"), 0),
        PredictionOutcome::Predicted
    );
    let p = s.pending().next().expect("one prediction");
    assert_eq!(
        (p.row, p.col),
        (3, 5),
        "echo at the synced cursor, not (0,0)"
    );
}

#[test]
fn enter_after_insert_predicts_newline_and_advances_row() {
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    for ch in ["h", "i"] {
        assert_eq!(
            s.predict_key_at(&key_text(ch), 0),
            PredictionOutcome::Predicted
        );
    }
    assert_eq!(s.cursor(), (0, 2));
    let enter = key_named(PhysicalKey::Enter, ModSet::empty());
    assert_eq!(s.predict_key_at(&enter, 0), PredictionOutcome::Predicted);
    assert_eq!(s.cursor(), (1, 0));
    assert_eq!(s.pending_len(), 3);
    let last = s.pending().last().expect("three predictions");
    assert_eq!(last.kind, PredictionKind::Newline);
    assert_eq!(last.row, 0);
    assert_eq!(last.col, 2);
}

// ---- prompt-boundary heuristic + Ctrl-U -------------

fn key_ctrl_u() -> KeyEvent {
    let mut ev = key_named(PhysicalKey::U, ModSet::CTRL);
    ev.text = None;
    ev
}

fn with(mut ev: KeyEvent, edit: impl FnOnce(&mut KeyEvent)) -> KeyEvent {
    edit(&mut ev);
    ev
}

/// Type `prior` from `start`, then assert `key` is skipped and leaves the
/// queue and cursor untouched. `glyph` is what the grid reports.
fn assert_skipped(
    name: &str,
    (cols, start): (u16, (u16, u16)),
    prior: &[KeyEvent],
    key: &KeyEvent,
    glyph: Option<char>,
) {
    let mut s = PredictionState::new(PredictiveConfig::enabled(), cols, 24);
    s.set_cursor(start.0, start.1);
    for ev in prior {
        assert_eq!(
            s.predict_key_at(ev, 0),
            PredictionOutcome::Predicted,
            "{name}"
        );
    }
    let (pending, cursor) = (s.pending_len(), s.cursor());
    let outcome = s.predict_key_with_grid(key, |_, _| glyph);
    assert_eq!(outcome, PredictionOutcome::Skipped, "{name}");
    assert_eq!((s.pending_len(), s.cursor()), (pending, cursor), "{name}");
}

#[test]
#[rustfmt::skip]
fn unsafe_keys_are_skipped_without_touching_state() {
    let named = |k| key_named(k, ModSet::empty());
    let (a, bs) = (key_text("a"), named(PhysicalKey::Backspace));
    let at = |row, col| (80, (row, col));
    assert_skipped("ctrl", at(0, 0), &[], &with(a.clone(), |e| e.mods = ModSet::CTRL), None);
    assert_skipped("alt", at(0, 0), &[], &with(a.clone(), |e| e.mods = ModSet::ALT), None);
    assert_skipped("release", at(0, 0), &[], &with(a.clone(), |e| e.action = KeyAction::Release), None);
    assert_skipped("no text", at(0, 0), &[], &with(a.clone(), |e| e.text = None), None);
    assert_skipped("DEL byte", at(0, 0), &[], &key_text("\x7f"), None);
    assert_skipped("tab", at(0, 0), &[], &named(PhysicalKey::Tab), None);
    assert_skipped("enter at col 0", at(0, 0), &[], &named(PhysicalKey::Enter), None);
    assert_skipped("enter on last row", at(23, 5), &[], &named(PhysicalKey::Enter), None);
    assert_skipped("backspace at col 0", at(0, 0), &[], &bs, None);
    assert_skipped("ctrl-u, boundary unknown", at(0, 8), &[], &key_ctrl_u(), None);
    assert_skipped("ctrl-u, nothing typed", at(0, 5), &[a, bs], &key_ctrl_u(), None);
    let ctrl_alt_u = with(key_ctrl_u(), |e| e.mods = ModSet::CTRL | ModSet::ALT);
    assert_skipped("ctrl-alt-u", at(0, 4), &[key_text("h")], &ctrl_alt_u, None);
    assert_skipped("insert at last column", (5, (0, 4)), &[], &key_text("x"), None);
    assert_skipped("wide at edge-1", (10, (0, 8)), &[], &key_text("中"), None);
    assert_skipped("lone combining mark", at(0, 0), &[], &key_text("\u{0301}"), None);
    assert_skipped("two clusters", at(0, 0), &[], &key_text("ab"), None);
    assert_skipped("left over blank", at(0, 5), &[], &named(PhysicalKey::ArrowLeft), None);
    assert_skipped("left at col 0", at(0, 0), &[], &named(PhysicalKey::ArrowLeft), Some('a'));
    assert_skipped("right over blank", at(0, 3), &[], &named(PhysicalKey::ArrowRight), None);
    assert_skipped("right at edge", (10, (0, 9)), &[], &named(PhysicalKey::ArrowRight), Some('x'));
    assert_skipped("right over wide at edge-1", (10, (0, 8)), &[], &named(PhysicalKey::ArrowRight), Some('中'));
}

#[test]
fn single_grapheme_inserts_carry_their_cell_width() {
    for (text, width) in [
        ("A", 1),
        ("é", 1),
        ("e\u{0301}", 1),
        ("中", 2),
        ("\u{1F1FA}\u{1F1F8}", 2),
        ("\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}", 2),
    ] {
        let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
        let ev = with(key_text(text), |e| e.mods = ModSet::SHIFT);
        assert_eq!(
            s.predict_key_at(&ev, 0),
            PredictionOutcome::Predicted,
            "{text}"
        );
        let p = s.pending().next().expect("one prediction");
        assert_eq!((p.text.as_str(), p.width), (text, width));
        assert_eq!(s.cursor(), (0, u16::from(width)), "{text}");
    }
}

#[test]
fn backspace_stops_at_prompt_boundary() {
    // Prompt ends at col 3; type one char then backspace twice. The
    // first backspace lands on the boundary (col 3); the second would
    // erase the prompt cell at col 2 — it must be refused.
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    s.set_cursor(0, 3);
    s.predict_key_at(&key_text("x"), 0);
    assert_eq!(s.cursor(), (0, 4));
    let bs = key_named(PhysicalKey::Backspace, ModSet::empty());
    assert_eq!(s.predict_key_at(&bs, 0), PredictionOutcome::Predicted);
    assert_eq!(s.cursor(), (0, 3));
    // Now at the boundary: cursor_col (3) <= bcol (3) → refuse.
    assert_eq!(s.predict_key_at(&bs, 0), PredictionOutcome::Skipped);
    assert_eq!(s.cursor(), (0, 3));
}

#[test]
fn backspace_without_known_boundary_keeps_eol_fallback() {
    // No typed input recorded yet (boundary unknown). The cursor sits
    // past col 0 — the conservative single end-of-line backspace is
    // still predicted (the shipped behaviour the feature must not
    // regress).
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    s.set_cursor(0, 6);
    let bs = key_named(PhysicalKey::Backspace, ModSet::empty());
    assert_eq!(s.predict_key_at(&bs, 0), PredictionOutcome::Predicted);
    assert_eq!(s.cursor(), (0, 5));
}

#[test]
fn ctrl_u_erases_typed_run_down_to_boundary() {
    // Prompt ends at col 4; type "hi" (cols 4, 5). Ctrl-U erases both
    // typed cells and parks the cursor on the boundary.
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    s.set_cursor(0, 4);
    s.predict_key_at(&key_text("h"), 0);
    s.predict_key_at(&key_text("i"), 0);
    assert_eq!(s.cursor(), (0, 6));
    let before = s.pending_len();
    assert_eq!(
        s.predict_key_at(&key_ctrl_u(), 0),
        PredictionOutcome::Predicted
    );
    assert_eq!(s.cursor(), (0, 4));
    // Two erase predictions appended (cols 5 then 4), blanking the
    // typed run, never the prompt.
    let erased: Vec<(u16, &str)> = s
        .pending()
        .skip(before)
        .map(|p| (p.col, p.text.as_str()))
        .collect();
    assert_eq!(erased, vec![(5, " "), (4, " ")]);
    for p in s.pending().skip(before) {
        assert_eq!(p.kind, PredictionKind::BackspaceEol);
        assert!(p.col >= 4, "never erase below the prompt boundary");
    }
}

#[test]
fn prompt_boundary_survives_same_row_reconcile_resync() {
    // The server echoes what we typed; reconcile resyncs the cursor on
    // the same row. The anchor must persist so a follow-up Ctrl-U
    // still knows where the prompt ends.
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    s.set_cursor(0, 3);
    s.predict_key_at(&key_text("a"), 0);
    // Same-row resync (e.g. drain after server echo at col 4).
    s.set_cursor(0, 4);
    assert_eq!(
        s.predict_key_at(&key_ctrl_u(), 0),
        PredictionOutcome::Predicted
    );
    assert_eq!(s.cursor(), (0, 3));
}

#[test]
fn prompt_boundary_is_forgotten_on_context_changes() {
    type Change = fn(&mut PredictionState);
    let changes: [(&str, Change); 4] = [
        ("row change", |s| s.set_cursor(2, 0)),
        ("enter", |s| {
            let enter = key_named(PhysicalKey::Enter, ModSet::empty());
            assert_eq!(s.predict_key_at(&enter, 0), PredictionOutcome::Predicted);
        }),
        ("resize", |s| s.set_viewport(100, 30)),
        ("clear", PredictionState::clear),
    ];
    for (name, change) in changes {
        let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
        s.set_cursor(0, 2);
        s.predict_key_at(&key_text("a"), 0);
        change(&mut s);
        // Back on the old row past the old anchor: a remembered
        // boundary would let Ctrl-U predict.
        s.set_cursor(0, 6);
        let outcome = s.predict_key_at(&key_ctrl_u(), 0);
        assert_eq!(outcome, PredictionOutcome::Skipped, "{name}");
    }
}

#[test]
fn set_viewport_clears_predictions() {
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    s.predict_key_at(&key_text("a"), 0);
    s.predict_key_at(&key_text("b"), 0);
    assert_eq!(s.pending_len(), 2);
    s.set_viewport(100, 30);
    assert_eq!(s.pending_len(), 0);
    s.set_cursor(50, 200);
    assert_eq!(s.cursor(), (29, 99));
}

/// An arrow over a known grid cell moves the predicted cursor by that
/// cell's width and queues one cursor prediction landing there.
#[test]
fn arrows_over_known_cells_advance_the_predict_cursor() {
    for (label, key, start_col, glyph, kind, end_col) in [
        (
            "left over 'a'",
            PhysicalKey::ArrowLeft,
            5,
            'a',
            PredictionKind::CursorLeft,
            4,
        ),
        (
            "right over 'x'",
            PhysicalKey::ArrowRight,
            3,
            'x',
            PredictionKind::CursorRight,
            4,
        ),
        (
            "right over wide",
            PhysicalKey::ArrowRight,
            3,
            '中',
            PredictionKind::CursorRight,
            5,
        ),
    ] {
        let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
        s.set_cursor(0, start_col);
        // The cell the arrow crosses: left of the cursor, or under it.
        let cell = if kind == PredictionKind::CursorLeft {
            start_col - 1
        } else {
            start_col
        };
        let ev = key_named(key, ModSet::empty());
        let outcome = s.predict_key_with_grid(&ev, |r, c| ((r, c) == (0, cell)).then_some(glyph));
        assert_eq!(outcome, PredictionOutcome::Predicted, "{label}");
        assert_eq!(s.cursor(), (0, end_col), "{label}");
        let p = s.pending().next().expect("one prediction");
        assert_eq!((p.kind, p.row, p.col), (kind, 0, end_col), "{label}");
    }
}
