//! The local input-lease ledger (ADR-0033, "take the wheel"): who owns
//! keystroke delivery to a local pane. The hub-side satellite ledger lives
//! in [`super::federation`].
//!
//! Both clear together on the holder's detach
//! (`ServerState::release_all_input_leases`); a stranded entry leaves a pane
//! nobody can type into. A lease taken with a TTL belongs to the taker's
//! principal instead and outlives the connection that took it. The protocol around the ledger (relays, `Seized`
//! and `Released` notifications) lives in the runtime, behind `ServerState`
//! accessors. Everything here is `pub(super)` and sync.

use std::collections::HashMap;

use phux_core::ids::ResourceId;

use super::client::ClientId;
use crate::policy::WatchedConnection;

/// The local input-lease ledger.
#[derive(Debug, Default)]
pub(crate) struct LeaseTable {
    /// Per-pane lease: only the holder's input reaches the PTY (others are
    /// dropped but still acked). Absent means `Open`.
    input: HashMap<ResourceId, ClientId>,
    /// The taker of a TTL lease, whose grant's principal it belongs to:
    /// every connection of it may type and give, the taker's detach leaves
    /// it held, and revoking the grant releases it.
    principals: HashMap<ResourceId, WatchedConnection>,
    /// Per-pane lease epoch (ADR-0163 §7): the number of holder changes,
    /// so `0` until the first grant. Kept after the lease is released so
    /// epochs never repeat while the pane lives.
    epochs: HashMap<ResourceId, u64>,
    /// Armed TTL expiry per pane (ADR-0033 `ttl_ms`). A woken timer acts only
    /// if its generation is still on file; generations come from a counter
    /// that never resets, and superseding an entry aborts its timer, so at
    /// most one timer lives per lease.
    expiry: HashMap<ResourceId, ExpiryEntry>,
    /// Source of expiry generations; never reset, so each is unique.
    next_expiry_generation: u64,
    /// Live timer-task count, for the regression test that re-arms do not
    /// accumulate tasks.
    #[cfg(test)]
    expiry_task_counter: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

/// One pane's armed TTL timer: its generation and, once spawned, its abort
/// handle.
#[derive(Debug)]
struct ExpiryEntry {
    generation: u64,
    /// `None` until the caller spawns the timer. A refresh in that window
    /// makes `attach_expiry_abort` report stale, and the caller aborts the
    /// handle itself.
    abort: Option<tokio::task::AbortHandle>,
}

impl LeaseTable {
    // -- local pane leases ----------------------------------------------

    // -- lease TTL (ADR-0033's `ttl_ms`, this lane) ----------------------

    /// A clone of the live TTL-timer-task counter.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn expiry_task_counter(&self) -> std::sync::Arc<std::sync::atomic::AtomicUsize> {
        std::sync::Arc::clone(&self.expiry_task_counter)
    }

    // -- disconnect teardown --------------------------------------------
}
