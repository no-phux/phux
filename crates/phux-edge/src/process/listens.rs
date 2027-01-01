//! Tells the server where this edge listens.

use std::time::Duration;

use phux_protocol::wire::{RemoteListenerSlot, RemoteListenerTransport};

use super::edge::Edge;
use super::words::ToServer;

/// So long an answer waits for listeners that are still being opened.
const OPENS_WITHIN: Duration = Duration::from_secs(2);

impl Edge {
    /// Answers once it is known what became of each listener that was asked for.
    pub(super) fn says_listeners(&self, ask: u64) {
        let edge = self.clone();
        tokio::task::spawn_local(async move {
            let known = async {
                loop {
                    let more = edge.0.recorded.notified();
                    if edge.knows_listeners() {
                        return;
                    }
                    more.await;
                }
            };
            drop(tokio::time::timeout(OPENS_WITHIN, known).await);
            let listeners = edge.0.reached_at.borrow().read().listeners;
            let ask = Some(ask);
            edge.say(&ToServer::Listeners { ask, listeners }).await;
        });
    }

    fn knows_listeners(&self) -> bool {
        let env = &self.0.listening.env;
        let report = self.0.reached_at.borrow().read();
        let is_there = |transport| {
            let mut slots = report.listeners.iter();
            slots.any(|slot| slot.transport == transport)
        };
        (env.ws_addr.is_none() || is_there(RemoteListenerTransport::Wss))
            && (env.quic_addr.is_none() || is_there(RemoteListenerTransport::Quic))
    }

    /// The server hears of each that is new.
    pub(super) fn has_listener(&self, slot: RemoteListenerSlot) {
        let mut reached_at = self.0.reached_at.borrow_mut();
        reached_at.record(slot);
        let listeners = reached_at.read().listeners;
        self.0.recorded.notify_waiters();
        let edge = self.clone();
        tokio::task::spawn_local(async move {
            let ask = None;
            edge.say(&ToServer::Listeners { ask, listeners }).await;
        });
    }
}
