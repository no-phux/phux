//! Carries out what has a time: a close that can't be undone any more, and the
//! end of a question that is asked for so long only.
//!
//! Such a close hides a block and lets its program run on. Nobody else ends
//! it: whoever asked may be gone, and so may the server that was asked. The
//! same is true of the question: whoever asked it may have been killed.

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
    pub(super) fn wait_for_due(&mut self) {
        let next = self.next_due();
        if next == self.closing.0.as_ref().map(|(at, _)| *at) {
            return;
        }
        if let Some((_, waits)) = self.closing.0.take() {
            waits.abort();
        }
        if let Some((host, at)) = self.host().zip(next) {
            let waits = tokio::task::spawn_local(end_from(host, at)).abort_handle();
            self.closing.0 = Some((at, waits));
        }
    }

    fn next_due(&self) -> Option<Stamp> {
        let closes = self.registry.model().closes().map(|close| close.until);
        closes.chain(self.registry.asks_end()).min()
    }

    /// End everything that is due.
    fn end_due(&mut self, now: Stamp) {
        self.registry.end_asks(now);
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

async fn end_from(host: Host, at: Stamp) {
    let mut left = at.as_millis().saturating_sub(now_stamp().as_millis());
    loop {
        tokio::time::sleep(Duration::from_millis(left)).await;
        let waits = host.with(|server, now| {
            server.end_due(now);
            server.next_due().is_some_and(|next| next <= at)
        });
        if !waits {
            return;
        }
        left = AGAIN_MS;
    }
}
