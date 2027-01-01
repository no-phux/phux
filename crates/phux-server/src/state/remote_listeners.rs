//! Remote listener bind outcomes on shared state (phux-kyna).

use std::sync::Arc;

use phux_protocol::wire::{RemoteListenerSlot, RemoteListenerTransport, RemoteListenersReport};

use crate::transport::quic::ReplyFailures;

/// What became of each listener that this process was asked for.
#[derive(Debug, Default)]
pub(crate) struct ListenerReport {
    slots: RemoteListenersReport,
    /// Watched so the report says when they cannot leave the host.
    quic_replies: Option<Arc<ReplyFailures>>,
}

impl ListenerReport {
    /// Record (or replace) one bind outcome.
    pub(crate) fn record(&mut self, slot: RemoteListenerSlot) {
        self.slots.upsert(slot);
    }

    /// Watch the configured QUIC listener's replies.
    pub(crate) fn watch_quic_replies(&mut self, replies: Arc<ReplyFailures>) {
        self.quic_replies = Some(replies);
    }

    /// The report filled so far, with any recent reply failure on the QUIC row.
    pub(crate) fn read(&self) -> RemoteListenersReport {
        let mut report = self.slots.clone();
        let failure = self
            .quic_replies
            .as_ref()
            .and_then(|replies| replies.recent());
        if let Some(slot) = report
            .listeners
            .iter_mut()
            .find(|slot| slot.bound && slot.transport == RemoteListenerTransport::Quic)
        {
            slot.reply_failure = failure;
        }
        report
    }
}
