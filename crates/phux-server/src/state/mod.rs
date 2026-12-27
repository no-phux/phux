//! Server-side state shared by the listener loop and per-client tasks.
//!
//! [`ServerState`] groups the session registry, attached clients, per-pane
//! subscribers, the event journal, metadata, leases, and process-level
//! bookkeeping into internal tables (each file below documents its own).
//! Client input does not pass through here; it goes to the pane actors.
//!
//! The server is one current-thread runtime with a `LocalSet` (ADR-0003,
//! ADR-0014). `ServerState` sits behind `Arc<Mutex<_>>` because it holds
//! `Send` handles and is used in a few sync contexts; critical sections are
//! short and never `.await` with the lock held.

use std::cell::Cell;
use std::sync::{Arc, Mutex, MutexGuard};

mod app_slots;
mod approvals;
mod bindings;
mod blocks;
pub use blocks::configure_block_model;
mod client;
mod client_table;
mod conditional_kill;
mod config;
mod construct;
mod controller;
pub(crate) mod credentials;
mod cwd;
mod delegations;
mod events;
mod federation;
mod hook_dispatch;
mod id_space;
mod journal;
mod lease_table;
mod leases;
mod legacy_snapshot;

mod lifecycle_state;
mod metadata;
mod notes;
mod org;
mod plugin_startup;
mod policy;
mod reap;
mod registration;
pub(crate) mod remote_listeners;
mod resolve;
mod resource_table;
mod retained;
mod roles;
mod session_table;
mod sessions;
mod sized_by;
mod snapshot;
pub(crate) mod unseen;
pub(crate) mod upgrade_blob;
mod viewport;

pub(crate) use app_slots::AppSlot;
pub use approvals::Decision;
pub(crate) use approvals::PendingApproval;
pub use client::{AttachError, ClientId};
use client_table::ClientTable;
pub use config::ApprovalLimits;
pub(crate) use config::StateConfig;
pub(crate) use federation::Federation;
pub(crate) use id_space::IdSpace;
pub(crate) use journal::now_unix_ms;
pub(crate) use retained::RetainPolicy;
// The mailbox payloads live in `crate::mailbox` so `state` and the actor
// share them without depending on each other.
pub use crate::mailbox::{DEFAULT_CLIENT_MAILBOX, Outbound};
use lease_table::LeaseTable;
use lifecycle_state::Lifecycle;
pub(crate) use metadata::MetadataStore;
pub(crate) use org::ActivationToken;
pub(crate) use org::OsKeys;
pub use org::now_stamp;
pub(crate) use registration::ResourceRegistrationError;
use resource_table::ResourceTable;
use session_table::SessionTable;
pub(crate) use upgrade_blob::RebuildError;

/// Opaque process-incarnation id advertised in `HELLO_OK`; `Debug` is
/// redacted so traces do not leak a stable correlation token.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ServerIncarnation([u8; 16]);

impl ServerIncarnation {
    #[allow(
        clippy::expect_used,
        reason = "a server cannot safely start without its OS-generated incarnation id"
    )]
    fn random() -> Self {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).expect("OS CSPRNG unavailable for server incarnation");
        Self(bytes)
    }
}

impl core::fmt::Debug for ServerIncarnation {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ServerIncarnation(<redacted>)")
    }
}

/// The connection and keyed operation behind a kill, stamped on the
/// `pane_closed` of every resource it closes (`docs/protocol.md`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CloseAttribution {
    /// The connection that sent the kill.
    pub actor: Option<ClientId>,
    /// The kill's `operation_id`, when it carried one.
    pub operation_id: Option<phux_protocol::ids::IdempotencyKey>,
}

/// Single owner of all server-side state; share it as [`SharedState`].
#[derive(Debug)]
pub(crate) struct ServerState {
    /// The organization registry plus per-session ledgers (last touch,
    /// frozen roots, last cwd); see [`session_table`].
    sessions: SessionTable,
    /// The organization store behind [`ServerState::commit`]; see [`org`].
    org: org::OrgSide,
    /// Everything keyed on a connected client; see [`client_table`].
    clients: ClientTable,
    /// The event journal (ADR-0123): one `seq` for every event and the
    /// replay ring, written only under this lock so order and snapshot cuts
    /// agree.
    journal: journal::Journal,
    /// Everything keyed on a live pane (handles, tokens, actor `JoinSet`,
    /// subscriptions, output pumps); see [`resource_table`].
    resources: ResourceTable,
    /// The local input-lease ledger (ADR-0033), released together with the
    /// satellite ledger in [`Federation`] on detach; see [`lease_table`].
    leases: LeaseTable,
    /// Live delegated agent credentials (ADR-0163 §5); see
    /// [`crate::delegation`].
    delegations: crate::delegation::DelegationTable,
    /// Every core-id ↔ wire-id mapping and the wire-id allocators (see
    /// [`IdSpace`]).
    pub idspace: IdSpace,
    /// Per-scope L3 metadata store; values are opaque.
    metadata: MetadataStore,
    /// Boot-time configuration, built before the state and never changed;
    /// see [`config`].
    config: StateConfig,
    /// Hub-only state (ADR-0007): satellite table, relays, links, spawn
    /// ledger, and satellite leases; empty on a non-hub server. See
    /// [`federation`].
    federation: Federation,
    /// Satellite uplinks this server keeps to hubs (ADR-0182).
    uplinks: crate::uplink::Uplinks,
    /// The ssh-agent broker (`docs/ssh.md#ssh-agent`).
    forward_agent: crate::runtime::forward::agent::Broker,
    /// Every connection's forward listeners (`docs/ssh.md#forwarding-a-port`).
    forward_registry: crate::runtime::forward::registry::Registry,
    /// Links panes asked to open, waiting on a client's answer.
    open_urls: crate::runtime::open_url::OpenUrls,
    /// Pastes panes asked for, waiting on a client's answer.
    clipboard_pastes: crate::runtime::clipboard::Pastes,
    /// Closes waiting out their Undo Close grace.
    held_closes: crate::runtime::undo_close::Held,
    /// Holds client frames while an upgrade carries the state across.
    /// Event-hook dispatcher; `None` when no hooks are configured (firing
    /// is then a no-op).
    hook_dispatcher: Option<crate::hooks::HookDispatcher>,
    /// `[[startup]]` supervisor. `None` until the accept loop's neighbor
    /// task is installed, and on servers that were not given a catalog.
    plugin_startup: Option<crate::plugin_startup::StartupHandle>,
    /// Rung on a config reload to re-read `[[mirrors]]`; `None` until the
    /// standing-mirror supervisor is installed.
    standing: Option<crate::runtime::standing::StandingHandle>,
    /// The config a reload diffs against, by top-level section.
    config_sections: crate::runtime::ConfigSections,
    /// Who wrote each `phux.push/v1/<device>` grant, and what was last
    /// pushed to it (ADR-0155).
    push_grants: crate::push::PushGrants,
    /// Process-scoped state: incarnation, connection count and idle clock
    /// (ADR-0063), self-exit arming, viewport stamps, upgrade context. See
    /// [`lifecycle_state`].
    lifecycle: Lifecycle,
    /// Each close's reason and attribution, from admission to reap.
    pending_closes: std::collections::HashMap<phux_core::ids::ResourceId, bindings::PendingClose>,
    /// Every resource whose exit watcher still runs, with its wire id once
    /// a kill reaped it ahead of its process (`docs/protocol.md#commands-events-resources`); see
    /// [`bindings`].
    exit_watches: std::collections::HashMap<
        (phux_core::ids::ResourceId, ActivationToken),
        Option<phux_protocol::ids::ResourceId>,
    >,
    /// Retain-on-exit bookkeeping (ADR-0124); see [`retained`].
    retained: retained::RetainedTable,
    /// Remote listener bind outcomes for `GET_STATE` and `phux doctor`.
    remote_listeners: remote_listeners::ListenerReport,
    /// The operation dedupe record (ADR-0053, ADR-0126), with its own lock
    /// so the input lane need not take this one.
    /// Each connection's typed-input count, by token, with its own lock.
    /// Held `SIGNAL` actions awaiting a decision (ADR-0128).
    approvals: approvals::ApprovalTable,
    pub(crate) credentials: credentials::CredentialBroker,
    /// Each app's own state, which the host holds without knowing its
    /// type; see [`app_slots`].
    app_slots: app_slots::AppSlots,
}

impl Default for ServerState {
    fn default() -> Self {
        Self::new()
    }
}

impl ServerState {
    /// The push-grant registry (ADR-0155).
    pub(crate) const fn push_grants(&self) -> &crate::push::PushGrants {
        &self.push_grants
    }

    /// Mutable push-grant registry (ADR-0155).
    pub(crate) const fn push_grants_mut(&mut self) -> &mut crate::push::PushGrants {
        &mut self.push_grants
    }

    /// The boot-time configuration this state was built with.
    #[must_use]
    pub(crate) const fn config(&self) -> &StateConfig {
        &self.config
    }

    /// The uplinks this server keeps to hubs as a satellite (ADR-0182).
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn uplinks(&self) -> &crate::uplink::Uplinks {
        &self.uplinks
    }

    pub(crate) const fn forward_agent_mut(
        &mut self,
    ) -> &mut crate::runtime::forward::agent::Broker {
        &mut self.forward_agent
    }
}

/// `Arc<Mutex<ServerState>>`, cloned by per-client tasks. Never `.await`
/// while holding the guard; a poisoned lock panics by design.
#[derive(Debug, Clone, Default)]
pub struct SharedState(Arc<Mutex<ServerState>>);

/// The `ServerState` this thread's [`SharedState::with`] is borrowing, so a
/// nested `with` on the same state does not lock again.
#[derive(Clone, Copy)]
struct BorrowedState {
    state: *const ServerState,
    arc: usize,
}

thread_local! {
    static BORROWED_STATE: Cell<BorrowedState> = const {
        Cell::new(BorrowedState {
            state: std::ptr::null(),
            arc: 0,
        })
    };
}

#[cfg(any(test, feature = "testing"))]
thread_local! {
    static LOCKS: Cell<u64> = const { Cell::new(0) };
}

/// Restores the previous [`BORROWED_STATE`] cell, including on unwind.
struct ClearBorrowed(BorrowedState);

impl Drop for ClearBorrowed {
    fn drop(&mut self) {
        BORROWED_STATE.with(|cell| cell.set(self.0));
    }
}

impl SharedState {
    /// Wrap a fresh [`ServerState`].
    #[must_use]
    pub fn new() -> Self {
        #[allow(
            clippy::arc_with_non_send_sync,
            reason = "single-threaded current-thread runtime; Mutex+Arc safety not required"
        )]
        let state = Arc::new(Mutex::new(ServerState::new()));
        Self(state)
    }

    /// Times this thread took a server's state lock.
    #[cfg(any(test, feature = "testing"))]
    #[must_use]
    pub fn locks_taken() -> u64 {
        LOCKS.with(Cell::get)
    }

    /// Lock the state (prefer [`Self::with`] / `Self::with_mut`).
    ///
    /// # Panics
    ///
    /// If a previous holder panicked mid-mutation; continuing with
    /// possibly inconsistent state is worse.
    #[allow(clippy::expect_used, reason = "poison panic is the intended behavior")]
    pub fn lock(&self) -> MutexGuard<'_, ServerState> {
        #[cfg(any(test, feature = "testing"))]
        LOCKS.with(|locks| locks.set(locks.get() + 1));
        self.0.lock().expect("ServerState mutex poisoned")
    }

    /// Scoped immutable access. Reentrant on this thread for the same state:
    /// a nested [`Self::with`] reuses the guard instead of locking again.
    #[allow(
        clippy::significant_drop_tightening,
        reason = "the guard backs the borrowed-state pointer until `f` returns"
    )]
    pub fn with<R>(&self, f: impl FnOnce(&ServerState) -> R) -> R {
        let arc = Arc::as_ptr(&self.0) as usize;
        let current = BORROWED_STATE.with(Cell::get);
        if current.arc == arc && !current.state.is_null() {
            // SAFETY: this thread's outer `with` stored `current.state` and
            // holds that mutex guard until it restores the previous cell.
            // The Arc address matches, so the pointer is this state, and the
            // outer borrow is shared.
            return f(unsafe { &*current.state });
        }
        let guard = self.lock();
        BORROWED_STATE.with(|cell| {
            cell.set(BorrowedState {
                state: std::ptr::from_ref(&*guard),
                arc,
            });
        });
        let restore = ClearBorrowed(current);
        let result = f(&guard);
        drop(restore);
        result
    }

    /// Scoped mutable access.
    pub(crate) fn with_mut<R>(&self, f: impl FnOnce(&mut ServerState) -> R) -> R {
        f(&mut self.lock())
    }
}

#[cfg(test)]
mod tests;
