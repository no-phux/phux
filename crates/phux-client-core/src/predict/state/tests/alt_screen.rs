use super::*;

// ---- phux-pxaj (reshaped by ADR-0090): adaptive tentative display -

fn contradicting_pass() -> ReconcileStats {
    ReconcileStats {
        confirmed: 0,
        contradicted: 1,
        pending: 0,
    }
}

/// Streak rules: three consecutive contradicting passes lock; two
/// consecutive clean passes lift; neutral (pending-only) passes move
/// neither streak; any contradiction in a pass counts as one.
#[test]
fn tentative_lock_follows_the_pass_streaks() {
    // x = contradicted, c = clean confirm, n = neutral, m = mixed.
    for (passes, tentative) in [
        ("xx", false),
        ("xxx", true),
        ("xxxc", true),
        ("xxxcc", false),
        ("xxxcxc", true),
        ("xxxcxcc", false),
        ("xxnnnnn", false),
        ("xxnnnnnx", true),
        ("xxxcnnnnn", true),
        ("xxxcnnnnnc", false),
        ("xcxcxcxcxcxc", false),
        ("mm", false),
        ("mmm", true),
    ] {
        let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
        for pass in passes.chars() {
            let (confirmed, contradicted, pending) = match pass {
                'x' => (0, 1, 0),
                'c' => (1, 0, 0),
                'n' => (0, 0, 2),
                _ => (2, 1, 0),
            };
            s.note_reconcile(ReconcileStats {
                confirmed,
                contradicted,
                pending,
            });
        }
        assert_eq!(s.is_tentative(), tentative, "{passes}");
    }
}

#[test]
fn turning_tentative_drops_the_pending_queue() {
    // The lock must drop in-flight predictions — they are exactly the
    // ghosts the server is contradicting.
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    s.predict_key_at(&key_text("h"), 0);
    s.predict_key_at(&key_text("i"), 0);
    assert_eq!(s.pending_len(), 2);
    for _ in 0..BACKOFF_THRESHOLD {
        s.note_reconcile(contradicting_pass());
    }
    assert!(s.is_tentative());
    assert_eq!(s.pending_len(), 0, "turning tentative drops the queue");
}

#[test]
fn tentative_survives_set_cursor() {
    // The re-anchor suspend is cleared by the next authoritative cursor
    // sync; the tentative lock must NOT be — otherwise a single
    // reconcile would re-show the overlay straight back into the
    // mispredict storm.
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    for _ in 0..BACKOFF_THRESHOLD {
        s.note_reconcile(contradicting_pass());
    }
    assert!(s.is_tentative());
    s.set_cursor(2, 4);
    assert!(s.is_tentative(), "tentative survives a cursor sync");
    s.predict_key_at(&key_text("a"), 0);
    assert!(!s.should_display(0), "still hidden after the sync");
}

// ---- ADR-0090: confirmation-gated alt-screen display --------------

fn alt_state() -> PredictionState {
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    s.set_alt_screen(true);
    s
}

fn key_esc() -> KeyEvent {
    key_named(PhysicalKey::Escape, ModSet::empty())
}

#[test]
fn an_overdue_front_hides_the_overlay_until_authority_catches_up() {
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    s.confirm_echo();
    s.predict_key_at(&key_text("a"), 1_000);
    assert!(s.should_display(1_000 + DISPLAY_TTL_MS));
    assert!(
        !s.should_display(1_001 + DISPLAY_TTL_MS),
        "past the TTL the guess is a ghost — hide until authority lands"
    );
    assert_eq!(s.displayable(1_001 + DISPLAY_TTL_MS).count(), 0);
    assert_eq!(s.pending_len(), 1, "the queue still reconciles normally");
}

#[test]
fn ttl_follows_the_front_of_the_queue() {
    // Staleness is measured at the front: dropping the old front
    // re-arms the overlay for the still-fresh suffix.
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    s.confirm_echo();
    s.predict_key_at(&key_text("a"), 0);
    s.predict_key_at(&key_text("b"), 900);
    assert!(!s.should_display(1_050), "front (t=0) is overdue");
    let _ = s.pop_front();
    assert!(s.should_display(1_050), "front is now the t=900 guess");
}

#[test]
fn a_main_screen_line_shows_nothing_until_the_program_echoes() {
    // `sudo` turns echo off after Enter: a password must never be drawn.
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    s.set_cursor(0, 2);
    s.predict_key_at(&key_text("l"), 0);
    assert!(!s.should_display(0), "no echo seen yet");
    s.confirm_echo();
    assert!(
        s.should_display(0),
        "the shell echoes: later keys draw at once"
    );
    s.predict_key_at(&key_named(PhysicalKey::Enter, ModSet::empty()), 0);
    assert!(
        !s.echo_confirmed(),
        "the next line may be a password prompt"
    );
    assert!(!s.should_display(0));
}

#[test]
fn alt_screen_enter_suspends_instead_of_predicting() {
    // Enter in a TUI submits (an agent prompt) or executes (vim) — the
    // primary-screen row+1 guess would anchor the burst wrong.
    let mut s = alt_state();
    s.set_cursor(5, 3);
    s.predict_key_at(&key_text("x"), 100);
    assert_eq!(s.pending_len(), 1);
    let enter = key_named(PhysicalKey::Enter, ModSet::empty());
    assert_eq!(s.predict_key_at(&enter, 150), PredictionOutcome::Skipped);
    assert_eq!(s.pending_len(), 0, "the burst dropped with the Enter");
    assert!(s.suspended, "suspended until the next cursor sync");
}

#[test]
fn alt_screen_esc_kills_the_latch_and_the_burst() {
    // vim insert mode echoes (latch earned); Esc leaves insert mode —
    // mode-changing input kills the evidence, so normal-mode motions
    // can never display, even before authority answers them.
    let mut s = alt_state();
    s.set_cursor(4, 0);
    s.predict_key_at(&key_text("a"), 100);
    s.confirm_echo();
    s.predict_key_at(&key_text("b"), 120);
    assert!(s.should_display(130), "insert mode earned the latch");

    assert_eq!(
        s.predict_key_at(&key_esc(), 200),
        PredictionOutcome::Skipped
    );
    assert_eq!(s.pending_len(), 0, "burst dropped with the mode");
    assert!(!s.echo_confirmed(), "Esc killed the evidence");
    s.set_cursor(4, 1); // next keypress reseeds (driver path)
    s.predict_key_at(&key_text("j"), 250);
    assert!(!s.should_display(260), "normal mode must re-earn echo");
}

#[test]
fn alt_screen_mode_changing_kills_the_latch_even_while_suspended() {
    // The suspended guard must not shadow the latch kill: Enter
    // suspends (latch kept), then Esc arrives before any cursor sync —
    // the evidence still dies.
    let mut s = alt_state();
    s.set_cursor(3, 2);
    s.predict_key_at(&key_text("a"), 100);
    s.confirm_echo();
    let enter = key_named(PhysicalKey::Enter, ModSet::empty());
    s.predict_key_at(&enter, 150); // suspended, latch alive
    assert!(s.suspended);
    assert!(s.echo_confirmed());
    s.predict_key_at(&key_esc(), 200);
    assert!(!s.echo_confirmed(), "Esc kills the latch mid-suspend");
}

#[test]
fn alt_screen_arrows_and_chords_are_mode_changing() {
    for ev in [
        key_named(PhysicalKey::ArrowLeft, ModSet::empty()),
        key_named(PhysicalKey::ArrowRight, ModSet::empty()),
        key_named(PhysicalKey::Tab, ModSet::empty()),
        key_named(PhysicalKey::U, ModSet::CTRL),
        key_named(PhysicalKey::A, ModSet::ALT),
    ] {
        let mut s = alt_state();
        s.set_cursor(2, 5);
        s.predict_key_at(&key_text("a"), 100);
        s.confirm_echo();
        assert_eq!(s.predict_key_at(&ev, 200), PredictionOutcome::Skipped);
        assert!(
            !s.echo_confirmed(),
            "{:?} must kill the alt-screen latch",
            ev.key
        );
    }
}

#[test]
fn alt_screen_backspace_is_predicted_not_mode_changing() {
    let mut s = alt_state();
    s.set_cursor(2, 5);
    s.predict_key_at(&key_text("a"), 100);
    s.confirm_echo();
    let bs = key_named(PhysicalKey::Backspace, ModSet::empty());
    assert_eq!(s.predict_key_at(&bs, 200), PredictionOutcome::Predicted);
    assert!(s.echo_confirmed(), "backspace leaves the latch alone");
}

#[test]
fn primary_screen_esc_does_not_suspend() {
    // Mode-changing handling is an alt-screen policy; on the primary
    // screen Esc falls through to the ordinary skip (no text payload)
    // without dropping the burst.
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    s.predict_key_at(&key_text("a"), 100);
    assert_eq!(
        s.predict_key_at(&key_esc(), 150),
        PredictionOutcome::Skipped
    );
    assert_eq!(s.pending_len(), 1, "burst survives Esc on the primary");
    assert!(!s.suspended);
}

#[test]
fn screen_transitions_drop_the_queue_and_the_evidence() {
    let mut s = PredictionState::new(PredictiveConfig::enabled(), 80, 24);
    s.predict_key_at(&key_text("a"), 100);
    s.confirm_echo();
    s.set_alt_screen(true);
    assert_eq!(s.pending_len(), 0, "anchors belong to the other screen");
    assert!(!s.echo_confirmed(), "evidence does not cross screens");
    s.set_cursor(0, 3);
    s.predict_key_at(&key_text("c"), 200);
    assert!(!s.should_display(210));
}

#[test]
fn resize_and_clear_both_drop_the_evidence() {
    // Both discontinuities (geometry shift, snapshot replay) must
    // force the latch to be re-earned — fail-safe, one RTT of warmup.
    let mut resized = alt_state();
    resized.confirm_echo();
    resized.set_viewport(81, 24);
    assert!(!resized.echo_confirmed(), "resize dropped the latch");

    let mut cleared = alt_state();
    cleared.confirm_echo();
    cleared.clear();
    assert!(!cleared.echo_confirmed(), "clear dropped the latch");
}
