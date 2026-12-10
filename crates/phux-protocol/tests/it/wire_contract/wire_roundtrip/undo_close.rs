//! `HOLD_CLOSE` and `REOPEN_CLOSED` round-trip.

use super::{Command, FrameKind, ResourceId, assert_round_trip};

#[test]
fn hold_and_reopen_round_trip() {
    let ids = vec![ResourceId::local(3), ResourceId::local(9)];
    for command in [
        Command::HoldClose {
            ids: ids.clone(),
            grace_ms: 90_000,
            end_session: false,
        },
        Command::HoldClose {
            ids: ids.clone(),
            grace_ms: 0,
            end_session: true,
        },
        Command::ReopenClosed { ids },
        Command::ReopenClosed { ids: Vec::new() },
    ] {
        assert_round_trip(&FrameKind::Command {
            request_id: 4,
            command,
        });
    }
}
