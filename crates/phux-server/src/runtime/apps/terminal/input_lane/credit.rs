//! Pane input credits (ADR-0144): typed input waits for room instead of
//! being dropped. Each Terminal owns [`INPUT_CREDITS`] permits; a request
//! holds one from its sender until the PTY writer wrote it. A saturated pane
//! makes the client's read loop wait (transport backpressure); the lane
//! itself never waits. A pane that drains nothing for [`INPUT_STALL_LIMIT`]
//! refuses explicitly until it drains again.
//!
//! [`INPUT_CREDITS`]: phux_terminal_api::actor::INPUT_CREDITS

#[cfg(test)]
mod tests {
    use super::*;
    use phux_terminal::actor::{INPUT_CREDITS, TerminalActor};

    /// A registered (not running) Terminal and its credit pool.
    fn terminal(state: &SharedState) -> (WireResourceId, InputCreditPool) {
        let bundle = TerminalActor::new(80, 24).expect("actor");
        let pool = bundle
            .handle
            .terminal()
            .expect("facet")
            .ordered_input
            .credits();
        let wire = state.with_mut(|s| {
            let pane = s.seed_session("s").1;
            s.register_resource_handle(pane, bundle.handle.clone(), bundle.token.clone())
                .unwrap()
        });
        (wire, pool)
    }

    /// A pane that drains nothing for the stall limit refuses explicitly,
    /// then refuses at once until a credit frees, then accepts again.
    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_stalled_pane_refuses_after_the_limit_then_recovers() {
        let state = SharedState::new();
        let (wire, pool) = terminal(&state);
        let mut held: Vec<_> = std::iter::from_fn(|| pool.try_take()).collect();
        assert_eq!(held.len(), INPUT_CREDITS);

        let mut credits = InputCredits::default();
        let started = tokio::time::Instant::now();
        assert_eq!(
            credits.acquire(&state, &wire).await.err(),
            Some(InputStalled)
        );
        assert!(started.elapsed() >= INPUT_STALL_LIMIT);

        let again = tokio::time::Instant::now();
        assert_eq!(
            credits.acquire(&state, &wire).await.err(),
            Some(InputStalled)
        );
        assert_eq!(
            again.elapsed(),
            Duration::ZERO,
            "a known stall refuses at once"
        );

        held.pop();
        let credit = credits.acquire(&state, &wire).await.expect("drained");
        assert!(credit.is_some_and(|credit| credit.is_from(&pool)));
        drop(held);
        assert_eq!(pool.available(), INPUT_CREDITS);
    }

    /// Input written without a credit shows the pane drained, as taking one
    /// does: the next stall gets its full wait again.
    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn an_inline_write_ends_a_remembered_stall() {
        let state = SharedState::new();
        let (wire, pool) = terminal(&state);
        let _held: Vec<_> = std::iter::from_fn(|| pool.try_take()).collect();
        let mut credits = InputCredits::default();
        assert!(credits.acquire(&state, &wire).await.is_err());

        credits.drained(&wire);
        let started = tokio::time::Instant::now();
        assert!(credits.acquire(&state, &wire).await.is_err());
        assert!(started.elapsed() >= INPUT_STALL_LIMIT, "it waited");
    }

    /// An id naming no local Terminal takes no credit; the lane refuses it.
    #[tokio::test(flavor = "current_thread")]
    async fn an_unknown_terminal_needs_no_credit() {
        let state = SharedState::new();
        let credit = InputCredits::default()
            .acquire(&state, &WireResourceId::local(99))
            .await;
        assert!(matches!(credit, Ok(None)));
    }
}
