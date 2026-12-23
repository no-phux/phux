//! Closes that wait while the server upgrades.

use std::time::Duration;

use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{Closer, HeldClose, MAX_GRACE, arrangement, end_after, settle};
use crate::state::{ClientId, ServerState, SharedState};
use crate::upgrade::blob::HeldCloseBlob;

/// The connection of a close from before the upgrade. Real ones count from 1.
const GONE: ClientId = ClientId(0);

/// The closes the new image is to go on with, each with the time it has left.
pub(crate) fn carry(s: &ServerState) -> Vec<HeldCloseBlob> {
    let now = Instant::now();
    let carried = s.held_closes().closes.iter().map(|close| {
        // As it was, in the record the store has a shape for.
        let before = arrangement(s, close.session).filter(|_| !close.before.is_empty());
        let before = before.map(|current| phux_core::Arrangement {
            groups: close.before.clone(),
            ..current
        });
        let left = close.until.saturating_duration_since(now);
        HeldCloseBlob {
            session: close.session,
            resources: close.keys.clone(),
            end_session: close.end_session,
            left_ms: u64::try_from(left.as_millis()).unwrap_or(u64::MAX),
            before: before.into_iter().collect(),
            by: close.by.actor.clone(),
            panes_by: close.pane_close_by.as_ref().map(|by| by.actor.clone()),
            recent: close.recent,
        }
    });
    carried.collect()
}

/// Go on with them. What did not cross the upgrade has nothing left to close.
pub(crate) fn resume(
    state: &SharedState,
    closes: &[HeldCloseBlob],
    root_token: &CancellationToken,
) {
    let by = |actor: &phux_core::Actor| Closer {
        client: GONE,
        actor: actor.clone(),
    };
    let waiting = state.with_mut(|s| {
        for close in closes {
            let left = Duration::from_millis(close.left_ms).min(MAX_GRACE);
            let before = close.before.first();
            let held = s.held_closes_mut();
            held.next += 1;
            held.closes.push(HeldClose {
                seq: held.next,
                keys: close.resources.clone(),
                session: close.session,
                before: before.map_or_default(|before| before.groups.clone()),
                end_session: close.end_session,
                pane_close_by: close.panes_by.as_ref().map(by),
                recent: close.recent,
                by: by(&close.by),
                until: Instant::now() + left,
            });
        }
        settle(s);
        let closes = s.held_closes().closes.iter();
        closes
            .map(|close| (close.seq, close.until))
            .collect::<Vec<_>>()
    });
    for (seq, until) in waiting {
        end_after(state, seq, until, root_token);
    }
}
