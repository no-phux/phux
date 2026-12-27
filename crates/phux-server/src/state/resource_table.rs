//! The per-resource engine table: every map keyed on a live resource, plus
//! the `JoinSet` owning the engine futures.
//!
//! Entries appear when a spawned engine is registered and go at reap. The
//! table is kind-agnostic (it never looks inside a facet) and owns only
//! bookkeeping: wire-id minting and metadata cleanup stay on
//! `ServerState`. Everything is `pub(super)` and sync.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use phux_protocol::ids::BootstrapId;
use tokio::task::{AbortHandle, JoinSet};
use tokio_util::sync::CancellationToken;

use super::ClientId;
use crate::resource::{ResourceHandle, ResourceId};

/// Last sequence a pump emitted before being superseded, so a replacement
/// resumes rather than replaying from zero.
pub(super) type LastValidAttachSequence = Arc<AtomicU64>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StreamDisposition {
    Active,
    Draining,
}

/// One generation of an `ATTACH_RESOURCE` output pump. A re-attach replaces
/// its predecessor (clients re-bootstrap to change profile or recover): the
/// old `cancel` fires and actual emitter tasks retain the completion fences.
/// Its bootstrap id is tombstoned so late frames are dropped.
#[derive(Debug)]
pub(super) struct AttachResourceGeneration {
    /// Fires to stop this pump.
    pub(super) cancel: CancellationToken,
    /// The publication owner hands this close fence to its actual emitter,
    /// or resolves it at tick publication/drop. Replacements use task fences.
    pub(super) source_done: CancellationToken,
    disposition: StreamDisposition,
    /// Highest sequence this generation emitted.
    pub(super) last_valid_seq: LastValidAttachSequence,
    /// Bootstrap id this generation streams under.
    pub(super) bootstrap_id: BootstrapId,
    /// Cancels a still-unpublished aggregate if any member is displaced.
    publication: Option<CancellationToken>,
}

/// An output task's lifetime; dropping the owner aborts the task.
#[derive(Debug)]
struct OutputPumpTask {
    abort: Option<AbortHandle>,
    done: CancellationToken,
    drain: Option<CancellationToken>,
    generation: LastValidAttachSequence,
}

impl Drop for OutputPumpTask {
    fn drop(&mut self) {
        if let Some(abort) = &self.abort {
            abort.abort();
        }
    }
}

/// Every resource-keyed table, plus client subscriptions and output pumps.
#[derive(Debug, Default)]
pub(crate) struct ResourceTable {
    /// Engine handles by core [`ResourceId`] (the engines run on the
    /// `LocalSet`, ADR-0014).
    handles: HashMap<ResourceId, ResourceHandle>,
    /// Engine cancellation tokens, usually children of the server root.
    /// Dropping one does not cancel.
    tokens: HashMap<ResourceId, CancellationToken>,
    // A session kill can remove the registry row before its termination
    // effect runs. Non-streaming engines remain addressable until reaped.
    executions: HashMap<(phux_core::ResourceKey, phux_core::ActivationId), ExecutionStop>,
    /// The engine futures. Their `!Send` futures were `spawn_local`ed; this
    /// table is dropped on the `LocalSet` thread at the end of `run_async`,
    /// so `Drop` never polls them cross-thread.
    tasks: JoinSet<()>,
    /// Clients observing each resource; empty lists are removed.
    subscribers: HashMap<ResourceId, Vec<ClientId>>,
    /// Per-`(client, terminal)` `ATTACH_RESOURCE` pump generations,
    /// cancelled by detach, disconnect, or reap.
    pumps: HashMap<(ClientId, ResourceId), AttachResourceGeneration>,
    /// All raw-output tasks (aggregate replacements, `SPAWN_RESOURCE`
    /// pumps); staged and published may coexist, and detach retires both.
    output_pumps: HashMap<(ClientId, ResourceId), Vec<OutputPumpTask>>,
    /// Next per-client bootstrap id block; monotonic, so tombstoned ids
    /// never recur.
    next_bootstrap: HashMap<ClientId, u64>,
    /// Retired wire ids remain detachable while final publication is pending.
    draining_resources: HashMap<phux_protocol::ids::ResourceId, ResourceId>,
    /// ADR-0109: for spawned resources, the spawner and whether another
    /// connection has used it since. No entry means not client-spawned.
    spawns: HashMap<ResourceId, SpawnRecord>,
}

/// Who spawned a resource and whether another connection used it since
/// (ADR-0109, `docs/protocol.md#receipts-retries-and-backpressure`).
#[derive(Debug, Clone, Copy)]
struct SpawnRecord {
    /// The spawning connection (its own use never counts).
    spawner: ClientId,
    /// Set once any other connection subscribes to or uses it.
    used_by_other: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ExecutionStop {
    pub graceful: CancellationToken,
    pub force: CancellationToken,
}

impl ResourceTable {
    // -- actor handles ------------------------------------------------

    /// Look up the [`ResourceHandle`] for `terminal`, if registered.
    #[must_use]
    pub(crate) fn handle(&self, terminal: ResourceId) -> Option<&ResourceHandle> {
        self.handles.get(&terminal)
    }

    /// Every registered resource id (no handle clones).
    #[must_use]
    pub(crate) fn resource_ids(&self) -> Vec<ResourceId> {
        self.handles.keys().copied().collect()
    }

    /// Register a bare engine token for `terminal`, with no handle.
    #[cfg(test)]
    pub(super) fn register_token_for_test(
        &mut self,
        terminal: ResourceId,
        token: CancellationToken,
    ) {
        self.tokens.insert(terminal, token);
    }

    // -- subscriptions ------------------------------------------------

    #[must_use]
    pub(crate) fn subscribers_for(&self, terminal: ResourceId) -> &[ClientId] {
        self.subscribers.get(&terminal).map_or(&[], Vec::as_slice)
    }

    // -- spawn provenance (ADR-0109) -----------------------------------

    // -- teardown -----------------------------------------------------
}

mod pumps;
