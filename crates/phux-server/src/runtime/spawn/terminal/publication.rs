//! Publication of a freshly spawned pane to its spawning client.

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use phux_terminal_api::native_state::NativeStateError;

    use super::{CAPTURE_ASKS, NativeRequestFailure, past_invalidation};

    /// Asks answered with `refusals` first, then `Ok`; how many were made.
    async fn asks(refusals: usize, refusal: fn() -> NativeRequestFailure) -> (bool, usize) {
        let made = Cell::new(0);
        let captured = past_invalidation(|| {
            made.set(made.get() + 1);
            let answer = if made.get() > refusals {
                Ok(())
            } else {
                Err(refusal())
            };
            std::future::ready(answer)
        })
        .await;
        (captured.is_ok(), made.get())
    }

    #[tokio::test(flavor = "current_thread")]
    async fn an_invalidated_first_capture_is_asked_for_again_not_failed() {
        let invalidated = || NativeRequestFailure::Refused(NativeStateError::Resize);
        assert_eq!(asks(0, invalidated).await, (true, 1));
        // A command that exited mid-capture: the second ask has its screen.
        assert_eq!(asks(1, invalidated).await, (true, 2));
        // Never forever.
        assert_eq!(asks(usize::MAX, invalidated).await, (false, CAPTURE_ASKS));
        // A real refusal, or a pane that is gone, is not asked about twice.
        let refused = || NativeRequestFailure::Refused(NativeStateError::LimitExceeded);
        assert_eq!(asks(1, refused).await, (false, 1));
        assert_eq!(asks(1, || NativeRequestFailure::Unsent).await, (false, 1));
    }
}
