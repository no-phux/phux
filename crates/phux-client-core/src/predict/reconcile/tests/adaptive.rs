use super::*;

// -- SRTT-adaptive display TTL -------------------------------------

fn confirm_insert_at(
    state: &mut PredictionState,
    text: &str,
    queued_at_ms: u64,
    confirmed_at_ms: u64,
) {
    state.set_cursor(0, 0);
    assert_eq!(
        state.predict_key_at(&key_text(text), queued_at_ms),
        PredictionOutcome::Predicted
    );
    let cells = [((0, 0), text)];
    let result =
        reconcile_terminal_output_per_cell_at(state, 0, 1, confirmed_at_ms, row_reader(&cells));
    assert_eq!(result.confirmed, 1);
}

#[test]
fn slow_confirmed_echo_stretches_the_display_ttl() {
    let mut state = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    confirm_insert_at(&mut state, "a", 100, 1_600);
    assert_eq!(state.display_ttl_ms(), 3_000);
    state.set_cursor(0, 1);
    state.predict_key_at(&key_text("b"), 10_000);
    assert!(state.should_display(13_000));
    assert!(!state.should_display(13_001));
}

#[test]
fn ttl_has_floor_cap_and_one_eighth_ewma_gain() {
    let mut fast = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    confirm_insert_at(&mut fast, "a", 100, 150);
    assert_eq!(fast.display_ttl_ms(), 1_000, "fast sample stays floored");

    let mut capped = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    confirm_insert_at(&mut capped, "a", 100, 60_100);
    assert_eq!(
        capped.display_ttl_ms(),
        5_000,
        "pathological sample is capped"
    );

    let mut smooth = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    confirm_insert_at(&mut smooth, "a", 100, 1_100);
    confirm_insert_at(&mut smooth, "b", 2_000, 4_000);
    assert_eq!(smooth.display_ttl_ms(), 2_250, "SRTT is 1125 ms");
}

#[test]
fn blank_clockless_and_backwards_confirms_do_not_sample() {
    let mut state = PredictionState::new(PredictiveConfig::enabled(), 80, 24);

    confirm_insert_at(&mut state, " ", 100, 9_000);
    confirm_insert_at(&mut state, "a", 0, 9_500);
    confirm_insert_at(&mut state, "b", 10_000, 9_999);

    assert_eq!(state.display_ttl_ms(), 1_000);
}

#[test]
fn srtt_survives_screen_clear_resize_and_contradiction() {
    let mut state = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    confirm_insert_at(&mut state, "a", 100, 2_100);
    assert_eq!(state.display_ttl_ms(), 4_000);

    state.set_alt_screen(true);
    state.clear();
    state.set_viewport(100, 30);
    state.set_cursor(0, 0);
    state.predict_key_at(&key_text("x"), 3_000);
    let _ = reconcile_terminal_output_per_cell_at(
        &mut state,
        0,
        1,
        3_100,
        row_reader(&[((0, 0), "X")]),
    );

    assert_eq!(state.display_ttl_ms(), 4_000);
}

#[test]
fn coalesced_cursor_motions_and_enter_confirm_without_contradiction() {
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    s.set_cursor(0, 5);
    assert_eq!(
        s.predict_key_with_grid(
            &key_named(PhysicalKey::ArrowLeft, ModSet::empty()),
            |_, _| Some('a')
        ),
        PredictionOutcome::Predicted
    );
    assert_eq!(
        s.predict_key_with_grid(
            &key_named(PhysicalKey::ArrowLeft, ModSet::empty()),
            |_, _| Some('a')
        ),
        PredictionOutcome::Predicted
    );
    let summary = reconcile_terminal_output_per_cell(&mut s, 0, 3, row_reader(&[]));
    assert_eq!(
        summary,
        ReconcileStats {
            confirmed: 2,
            contradicted: 0,
            pending: 0
        }
    );
    assert_eq!(s.cursor(), (0, 3));

    // ArrowLeft + Enter coalesced into one output frame.
    s.set_cursor(0, 2);
    assert_eq!(
        s.predict_key_with_grid(
            &key_named(PhysicalKey::ArrowLeft, ModSet::empty()),
            |_, _| Some('a')
        ),
        PredictionOutcome::Predicted
    );
    assert_eq!(
        s.predict_key(&key_named(PhysicalKey::Enter, ModSet::empty())),
        PredictionOutcome::Predicted
    );
    let summary = reconcile_terminal_output_per_cell(&mut s, 1, 0, row_reader(&[]));
    assert_eq!(
        summary,
        ReconcileStats {
            confirmed: 2,
            contradicted: 0,
            pending: 0
        }
    );
    assert_eq!(s.cursor(), (1, 0));

    // An unexpected leftward jump NOT explained by a queued left motion still contradicts
    // even when a rightward Insert follows in the queue.
    s.set_cursor(0, 5);
    assert_eq!(
        s.predict_key_with_grid(
            &key_named(PhysicalKey::ArrowLeft, ModSet::empty()),
            |_, _| Some('a')
        ),
        PredictionOutcome::Predicted
    );
    assert_eq!(s.predict_key(&key_text("x")), PredictionOutcome::Predicted);
    let summary = reconcile_terminal_output_per_cell(&mut s, 0, 0, row_reader(&[]));
    assert_eq!(summary.contradicted, 2);
    assert_eq!(s.pending_len(), 0);
}

#[test]
fn coalesced_backspace_then_replacement_char_confirms_without_contradiction() {
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    s.set_cursor(0, 2);
    assert_eq!(
        s.predict_key(&key_named(PhysicalKey::Backspace, ModSet::empty())),
        PredictionOutcome::Predicted
    );
    assert_eq!(s.predict_key(&key_text("a")), PredictionOutcome::Predicted);
    let summary = reconcile_terminal_output_per_cell(&mut s, 0, 2, row_reader(&[((0, 1), "a")]));
    assert_eq!(
        summary,
        ReconcileStats {
            confirmed: 2,
            contradicted: 0,
            pending: 0
        }
    );
    assert_eq!(s.cursor(), (0, 2));

    // Blank space must never confirm a non-blank insert on a non-echoing alt-screen.
    let mut alt = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    alt.set_alt_screen(true);
    alt.set_cursor(0, 2);
    assert_eq!(
        alt.predict_key(&key_text("a")),
        PredictionOutcome::Predicted
    );
    assert_eq!(
        alt.predict_key(&key_named(PhysicalKey::Backspace, ModSet::empty())),
        PredictionOutcome::Predicted
    );
    assert_eq!(
        alt.predict_key(&key_text(" ")),
        PredictionOutcome::Predicted
    );
    let summary = reconcile_terminal_output_per_cell(&mut alt, 0, 2, row_reader(&[((0, 2), " ")]));
    assert_eq!(summary.confirmed, 0);
    assert!(!alt.echo_confirmed());
    assert!(!alt.should_display(0));
}

#[test]
fn backspace_over_wide_glyph_steps_back_two_columns() {
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    s.set_cursor(0, 2);
    // Unconfirmed pending wide glyph
    assert_eq!(s.predict_key(&key_text("中")), PredictionOutcome::Predicted);
    assert_eq!(s.cursor(), (0, 4));
    assert_eq!(
        s.predict_key(&key_named(PhysicalKey::Backspace, ModSet::empty())),
        PredictionOutcome::Predicted
    );
    assert_eq!(s.cursor(), (0, 2));

    // Confirmed wide glyph on the authoritative grid
    let mut s2 = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    s2.set_cursor(0, 4);
    assert_eq!(
        s2.predict_key_with_grid(
            &key_named(PhysicalKey::Backspace, ModSet::empty()),
            |r, c| (r == 0 && (c == 2 || c == 3)).then_some('中')
        ),
        PredictionOutcome::Predicted
    );
    assert_eq!(s2.cursor(), (0, 2));
    let summary = reconcile_terminal_output_per_cell(&mut s2, 0, 2, row_reader(&[]));
    assert_eq!(
        summary,
        ReconcileStats {
            confirmed: 2,
            contradicted: 0,
            pending: 0
        }
    );
}
