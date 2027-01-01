//! A closed phone's Lock Screen card
//! ([Live Activity](../../../../docs/protocol-files.md#live-activity)).
//!
//! A phone registers `phux.live/v1/<device>` like a push grant. While the
//! connection that wrote it is gone, the server posts how many agents wait
//! on the person and how many work whenever either count moves; the gateway
//! turns that into an `ActivityKit` push. Counts only: no pane, session or
//! question leaves the host.

use super::GrantValue;

/// Agents waiting on the person (blocked, or an action held for approval)
/// and agents working.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    /// How many wait for the person.
    pub waiting: usize,
    /// How many work.
    pub working: usize,
}

/// Tell the phone of `target`, and say what the push service answered.
///
/// # Errors
///
/// When it can't be reached.
pub async fn post(target: &GrantValue, counts: Counts) -> Result<u16, String> {
    let body = serde_json::json!({
        "schema_version": 1,
        "host": target.host,
        "waiting": counts.waiting,
        "working": counts.working,
    });
    super::post_json(target, &body).await
}
