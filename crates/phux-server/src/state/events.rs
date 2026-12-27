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

use std::collections::HashMap;
use std::sync::Arc;

use phux_protocol::ids::ResourceId as WireResourceId;
use phux_protocol::scope::EffectiveScopeSet;
use phux_protocol::wire::frame::ResourceEventType;
use tokio::sync::{Notify, mpsc};

#[cfg(doc)]
use super::ServerState;
use crate::mailbox::Outbound;

mod fanout;
mod subscription;

/// Scope of an agent-event subscription.
///
/// [`Self::Server`] is every local event; [`Self::Terminal`] is that
/// Terminal and its children's lifecycle edges (ADR-0104 §2). A satellite
/// Terminal is only ever a Terminal scope.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum EventScope {
    /// Every event the server emits for a local resource.
    Server,
    /// Only events concerning this Terminal.
    Terminal(WireResourceId),
}

/// A `SUBSCRIBE_RESOURCE_EVENTS` type filter; empty admits all. Lifecycle,
/// supervisory control, and `source_gap` always pass.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct EventFilter(Vec<ResourceEventType>);

/// A cursor replay still being pulled from the ring.
#[derive(Debug, Clone, Copy)]
struct PendingReplay {
    /// The last `seq` the replay has handed out (or reported missing).
    cursor: u64,
    /// A gap owed before the replay's first entry.
    leading_gap: Option<(u64, u64)>,
}

/// One client's event subscription: mailbox (a `watch` client never
/// attaches), scopes, and delivery state.
#[derive(Debug)]
pub(crate) struct EventSubscription {
    /// The client's outbound mailbox.
    pub(crate) tx: mpsc::Sender<Outbound>,
    /// Scopes this client watches, each with its type filter.
    pub(crate) scopes: HashMap<EventScope, EventFilter>,
    /// Opened with `after_seq`, proving it decodes this draft.
    journal_aware: bool,
    /// Sequences this subscription missed and has not yet been told about.
    gap: Option<(u64, u64)>,
    /// A cursor replay still owed; live events wait for it so the stream
    /// stays monotone.
    replay: Option<PendingReplay>,
    /// Highest `seq` given or reported missing; nothing at or below recurs.
    delivered: u64,
    /// Woken when the subscription is owed work its mailbox could not take.
    wake: Arc<Notify>,
    /// A pump has been started for this subscription.
    pump_claimed: bool,
    /// Distinguishes this subscription from others for the same client.
    epoch: u64,
    /// A scoped grant's clauses: only events it may `OBSERVE` are delivered
    /// or replayed. `None` for the owner's grant.
    observe: Option<EffectiveScopeSet>,
}

#[cfg(test)]
mod tests;
