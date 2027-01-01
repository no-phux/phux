//! The link supervisor: backoff, redial, fail-closed, token rereads, keepalive, and cancellation.

use super::*;

#[test]
fn ws_idle_error_trips_only_at_the_limit() {
    assert!(ws_idle_error(Duration::ZERO).is_none());
    assert!(
        ws_idle_error(
            LINK_IDLE_TIMEOUT
                .checked_sub(Duration::from_secs(1))
                .expect("idle timeout exceeds one second"),
        )
        .is_none()
    );
    let reason = ws_idle_error(LINK_IDLE_TIMEOUT).expect("at the limit");
    assert!(reason.contains("idle limit 30s"), "{reason}");
    assert!(ws_idle_error(LINK_IDLE_TIMEOUT * 2).is_some());
}
