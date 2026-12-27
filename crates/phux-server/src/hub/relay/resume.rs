//! Keeping every content subscriber drawn, asked for, or told.
//!
//! A subscriber is drawn while its gate is open on the live, ready generation.
//! Otherwise it has a deadline, and at the deadline the hub asks the satellite
//! for a fresh bootstrap or, past a few asks, fails the subscription. Events
//! (an answer, an overflow, a redial) only move the deadline;
//! `RelaySession::settle_undrawn` is the one place that acts on it.

#[cfg(test)]
mod tests {
    use super::*;

    /// A consumer whose asks are answered but never draw it runs out of them
    /// on the real clock, each wait served in full.
    #[test]
    fn asks_that_are_answered_but_never_drawn_run_out() {
        let mut attach = ContentAttach {
            resource_kind: None,
            bootstrap_profile: None,
            bootstrap_limits: None,
            deadline: None,
            asks: 0,
            asked_at: None,
        };
        let mut now = Instant::now();
        for _ in 0..MAX_BOOTSTRAP_ASKS {
            assert!(attach.spend_ask(now));
            attach.hurry();
            now += attach.deadline.expect("hurried") - Instant::now();
        }
        assert!(!attach.spend_ask(now), "the last wait outlived ASK_WINDOW");
    }
}
