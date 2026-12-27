//! Agent-event subscriptions and the one fan-out path (ADR-0123,
//! `docs/protocol.md#receipts-retries-and-backpressure`).
//!
//! `SUBSCRIBE_EVENTS` (unfiltered) and `SUBSCRIBE_RESOURCE_EVENTS` (a
//! Terminal scope with a type filter) share one registry, so each client
//! has one subscription and gets an event once; the latest subscribe to a
//! scope sets its filter. Every event is stamped by the journal under the
//! state lock and offered with a non-blocking send, and a subscription's
//! `seq`s are monotone across its scopes. Work its mailbox cannot take yet
//! (a `journal_gap`, the rest of a cursor replay) stays owed and wakes the
//! connection's pump ([`ServerState::next_owed_event_frame`]).

#[cfg(doc)]
use super::ServerState;

mod fanout;
mod subscription;

#[cfg(test)]
mod tests;
