//! Carries out a close whose time to undo it is over.
//!
//! Such a close hides a block and lets its program run on. Nobody else ends
//! it: whoever asked may be gone, and so may the server that was asked.

use std::time::Duration;

use phux_core::Stamp;
use phux_core::block::Op;
use tokio::task::AbortHandle;

use super::host::{Host, Server};
use crate::state::now_stamp;

/// One that could not be stored is tried again after this long. An estimate.
const AGAIN_MS: u64 = 1_000;

/// The next time that one is due, and the task that waits for it.
#[derive(Debug, Default)]
pub(super) struct Closing(Option<(Stamp, AbortHandle)>);

impl Server {
    /// Wait for the one that is due first, if that is not waited for yet.
    pub(super) fn wait_to_close(&mut self) {
        let closes = self.registry.model().closes();
        let next = closes.map(|close| close.until).min();
        if next == self.closing.0.as_ref().map(|(at, _)| *at) {
            return;
        }
        if let Some((_, waits)) = self.closing.0.take() {
            waits.abort();
        }
        if let Some((host, at)) = self.host().zip(next) {
            let waits = tokio::task::spawn_local(close_from(host, at)).abort_handle();
            self.closing.0 = Some((at, waits));
        }
    }

    /// End everything that is due.
    fn close_due(&mut self, now: Stamp) {
        let closes = self.registry.model().closes();
        let due = closes.filter(|close| close.until <= now);
        let due: Vec<_> = due.map(|close| close.close).collect();
        for close in due {
            if let Err(why) = self.settle(&Op::CloseExpired { close }, Vec::new(), now) {
                // An earlier one may have ended it too, and that is no fault.
                tracing::debug!(%why, "what was closed did not end now");
            }
        }
    }
}

async fn close_from(host: Host, at: Stamp) {
    let mut left = at.as_millis().saturating_sub(now_stamp().as_millis());
    loop {
        tokio::time::sleep(Duration::from_millis(left)).await;
        let waits = host.with(|server, now| {
            server.close_due(now);
            let mut closes = server.registry.model().closes();
            closes.any(|close| close.until <= at)
        });
        if !waits {
            return;
        }
        left = AGAIN_MS;
    }
}
