//! The kind-neutral resource substrate.
//!
//! Every resource has the same backing-agnostic surface: an ordered output
//! stream with a checked `u64` sequence, and a lifecycle.
//! [`ResourceCore`] owns it engine-side; [`ResourceHandle`] is the
//! `Send + Clone` channel set the host holds.
//!
//! Per-kind channels are the facet: an opaque [`ResourceFacet`] the host
//! stores without knowing its type, reached only through
//! [`ResourceHandle::facet`], the single source of [`WrongResourceKind`].
//! An app owns its facet type, so this crate names no kind's internals, and a
//! surface only some kinds offer is a [companion](ResourceHandle::companion).
//! In every engine, `!Send` state stays in one `spawn_local` task.

use std::sync::atomic::{AtomicUsize, Ordering};

use bytes::Bytes;
use tokio::sync::{broadcast, oneshot};
use tokio_util::sync::CancellationToken;

pub mod creator;
pub mod cwd_query;
pub mod handoff_env;
pub mod proc_query;

pub use phux_core::resource::ResourceKind;

/// The server's wall clock in Unix milliseconds, `0` if it reads before the
/// epoch.
#[must_use]
pub fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

/// Default capacity of the per-resource output broadcast.
pub const DEFAULT_OUTPUT_BROADCAST: usize = 256;

/// Process-wide override of [`DEFAULT_OUTPUT_BROADCAST`] (never zero).
static OUTPUT_BROADCAST_CAPACITY: AtomicUsize = AtomicUsize::new(DEFAULT_OUTPUT_BROADCAST);

/// Capacity for a new output broadcast; production always gets the
/// default.
#[must_use]
pub fn output_broadcast_capacity() -> usize {
    OUTPUT_BROADCAST_CAPACITY.load(Ordering::Relaxed).max(1)
}

// ---- output stream ----------------------------------------------------------

/// What a resource says to everyone who follows it, in order.
#[derive(Clone, Debug)]
pub enum ResourceOutput {
    /// Bytes as the program wrote them.
    Live {
        /// Resource-global, strictly increasing raw output sequence.
        seq: u64,
        /// Verbatim output bytes for this sequence.
        bytes: Bytes,
        /// When the producer read these bytes.
        at: std::time::Instant,
    },
    /// It has another size, and what is shown was laid out anew.
    Resized,
}

// ---- handle -----------------------------------------------------------------

/// A facet operation requested of a resource of another kind (wire:
/// `WRONG_RESOURCE_KIND`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("resource is {actual}, operation requires {required}")]
pub struct WrongResourceKind {
    /// The kind the operation needs.
    pub required: ResourceKind,
    /// The kind the resource actually is.
    pub actual: ResourceKind,
}

/// The kind-specific channel set of one resource. The app that serves
/// [`Self::KIND`] owns the type; the host stores it opaquely.
pub trait ResourceFacet: std::any::Any + Send + Sync {
    /// The kind whose channels this facet carries.
    const KIND: ResourceKind;
}

/// `Send + Clone` handle to one resource's engine. Every field
/// but `facet` exists for every kind.
#[derive(Debug, Clone)]
pub struct ResourceHandle {
    /// Which engine is behind this handle.
    pub kind: ResourceKind,
    /// What it says.
    pub output: broadcast::Sender<ResourceOutput>,
    /// The kind-specific channels. Reach them through [`Self::facet`].
    facet: std::sync::Arc<dyn std::any::Any + Send + Sync>,
    /// Surfaces beyond the facet, newest first (see [`Self::companion`]).
    companions: std::sync::Arc<[Companion]>,
}

/// One value in [`ResourceHandle`]'s companion list.
type Companion = std::sync::Arc<dyn std::any::Any + Send + Sync>;

impl ResourceHandle {
    /// A handle for a resource of `F::KIND`, carrying `facet`.
    #[must_use]
    pub fn new<F: ResourceFacet>(output: broadcast::Sender<ResourceOutput>, facet: F) -> Self {
        Self {
            kind: F::KIND,
            output,
            facet: std::sync::Arc::new(facet),
            companions: std::sync::Arc::from([]),
        }
    }

    /// This handle with `companion` added; a later one of the same type
    /// shadows an earlier one.
    #[must_use]
    pub fn with_companion<C: std::any::Any + Send + Sync>(mut self, companion: C) -> Self {
        let added: Companion = std::sync::Arc::new(companion);
        self.companions = std::iter::once(added)
            .chain(self.companions.iter().cloned())
            .collect();
        self
    }

    /// A surface of type `C` this resource offers beyond its facet, for
    /// callers that need it without knowing the resource's kind. The crate
    /// that owns `C` defines what it means.
    #[must_use]
    pub fn companion<C: std::any::Any>(&self) -> Option<&C> {
        self.companions
            .iter()
            .find_map(|companion| companion.downcast_ref::<C>())
    }

    /// This resource's facet of type `F`.
    ///
    /// # Errors
    ///
    /// [`WrongResourceKind`] when this resource is not of `F::KIND`.
    pub fn facet<F: ResourceFacet>(&self) -> Result<&F, WrongResourceKind> {
        self.facet.downcast_ref::<F>().ok_or(WrongResourceKind {
            required: F::KIND,
            actual: self.kind,
        })
    }
}

// ---- engine-side core -------------------------------------------------------

/// The engine-side half of a resource: output sequence and broadcast and
/// lifecycle, owned by one engine task.
pub struct ResourceCore {
    /// Which engine owns this core.
    pub kind: ResourceKind,
    /// Resource-global raw output sequence; advanced only by
    /// [`Self::next_seq`].
    pub seq: u64,
    /// Output sender; the seed receiver was dropped, so `receiver_count()`
    /// counts live subscribers.
    pub output_tx: broadcast::Sender<ResourceOutput>,
    /// Fired once when the backing exits.
    pub exit_notify: Option<oneshot::Sender<phux_core::process::ExitOutcome>>,
    /// Cancellation token the engine watches (dropping does not cancel).
    pub token: CancellationToken,
}

/// Sender halves paired with a fresh [`ResourceCore`].
#[derive(Debug)]
pub struct ResourceCoreChannels {
    /// Output broadcast sender, cloned into the handle.
    pub output: broadcast::Sender<ResourceOutput>,
    /// Fires with the exit outcome.
    pub exit_notify: oneshot::Receiver<phux_core::process::ExitOutcome>,
}

impl ResourceCore {
    /// Build a core for `kind`, watching `token`.
    #[must_use]
    pub fn new(
        kind: ResourceKind,
        token: CancellationToken,
        output_capacity: usize,
    ) -> (Self, ResourceCoreChannels) {
        let (output_tx, _seed_rx) = broadcast::channel(output_capacity);
        let (exit_tx, exit_rx) = oneshot::channel();
        let core = Self {
            kind,
            seq: 0,
            output_tx: output_tx.clone(),
            exit_notify: Some(exit_tx),
            token,
        };
        let channels = ResourceCoreChannels {
            output: output_tx,
            exit_notify: exit_rx,
        };
        (core, channels)
    }

    /// Which engine owns this core.
    #[must_use]
    pub const fn kind(&self) -> ResourceKind {
        self.kind
    }

    /// The last output sequence issued (`0` before the first).
    #[must_use]
    pub const fn seq(&self) -> u64 {
        self.seq
    }

    /// Advance the output sequence; `None` when exhausted (never wraps).
    pub const fn next_seq(&mut self) -> Option<u64> {
        match self.seq.checked_add(1) {
            Some(seq) => {
                self.seq = seq;
                Some(seq)
            }
            None => None,
        }
    }

    /// Report the backing's exit once.
    pub fn notify_exit(&mut self, outcome: phux_core::process::ExitOutcome) {
        if let Some(tx) = self.exit_notify.take() {
            let _ = tx.send(outcome);
        }
    }
}

impl std::fmt::Debug for ResourceCore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResourceCore")
            .field("kind", &self.kind)
            .field("seq", &self.seq)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests;
