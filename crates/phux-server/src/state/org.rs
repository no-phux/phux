//! The organization write path (ADR-0162): [`ServerState::commit`] is the
//! only way a session, resource, or arrangement record changes.
//!
//! Order, all under the state lock: `phux_core::apply` validates the
//! command against the in-memory [`Org`]; the transition, its receipt, and
//! the journal position commit to the [`OrgStore`] in one transaction; only
//! then does the [`phux_core::Registry`] mirror it. A failed store write
//! refuses the command and leaves memory exactly as it was.
//!
//! Executor reports (`ActivationStarted`, `ActivationEnded`,
//! `ActivationLost`) commit as [`Actor::system`]; core refuses them from
//! anyone else.

use std::collections::{BTreeMap, HashSet};

use phux_core::ids::ResourceId;
use phux_core::{
    FreshKeys, InstanceId, OperationId, Org, Outcome, ProcIdentity, ResourceKey, Stamp,
};

use super::ServerState;
use crate::org_store::{MemOrgStore, OrgStore};

mod activation;
mod create;
mod first_free;
mod journal;
pub(crate) use lifecycle::ActivationToken;

/// [`FreshKeys`] from the OS CSPRNG.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct OsKeys;

impl FreshKeys for OsKeys {
    #[allow(
        clippy::expect_used,
        reason = "a server cannot mint record keys without its OS CSPRNG"
    )]
    fn fresh(&mut self) -> [u8; 16] {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).expect("OS CSPRNG unavailable for a record key");
        bytes
    }
}

/// Wall-clock now as a [`Stamp`]; `0` for a clock before the epoch.
#[must_use]
pub fn now_stamp() -> Stamp {
    Stamp(super::now_unix_ms())
}

/// The store behind [`ServerState::commit`] and whether the server is
/// shutting down.
#[derive(Debug)]
pub(super) struct OrgSide {
    pub(super) store: Box<dyn OrgStore>,
    keys: OsKeys,
    /// Set once shutdown begins: resources torn down by shutdown keep their
    /// records as they are, so the next start reconciles them like a crash.
    shutting_down: bool,
    /// Whether the records came from a store that already held them; a
    /// resume then trusts the store over the blob's copies.
    pub(super) loaded: bool,
    /// Resources a `RESOURCE_TERMINATE` is ending: their reap records the
    /// outcome and leaves the record to its exit policy instead of removing
    /// it, as a legacy kill does.
    terminating: std::collections::HashSet<ResourceId>,
    /// Members a `SESSION_KILL` has already deleted in the store. Reaping
    /// their engines must not write another transition: memory still has the
    /// records, and that write would put the rows back.
    retirement_suppressed: HashSet<ResourceKey>,
    /// Executor evidence waiting for a durable store write.
    pending_reports: std::collections::VecDeque<lifecycle::PendingActivation>,
    /// Wakes this server's report retry task; never shared between servers.
    report_wake: std::sync::Arc<tokio::sync::Notify>,
    /// Executor evidence offers to the store, for backoff tests.
    #[cfg(test)]
    persist_attempts: u64,
    /// Operations with a stored receipt this binary could not decode, and
    /// when they committed. Whether a retry would repeat their effects is
    /// unknown, so [`ServerState::persist_command_from`] refuses their ids
    /// until the receipts would have expired.
    unreadable_receipts: BTreeMap<OperationId, Stamp>,
}

impl OrgSide {
    pub(super) fn memory() -> Self {
        Self {
            store: Box::new(MemOrgStore::default()),
            keys: OsKeys,
            shutting_down: false,
            loaded: false,
            terminating: std::collections::HashSet::new(),
            retirement_suppressed: HashSet::new(),
            pending_reports: std::collections::VecDeque::new(),
            report_wake: std::sync::Arc::default(),
            #[cfg(test)]
            persist_attempts: 0,
            unreadable_receipts: BTreeMap::new(),
        }
    }
}

pub(super) mod launch;
pub(crate) mod operation;

/// A fresh organization for a server that has no store yet: a new
/// authority and its empty Intake, with its empty arrangement.
#[must_use]
pub(crate) fn fresh_org(instance: InstanceId, now: Stamp) -> Org {
    let mut keys = OsKeys;
    let mut org = Org::new(
        phux_core::AuthorityId::from_bytes(keys.fresh()),
        phux_core::SessionKey::from_bytes(keys.fresh()),
        instance,
        now,
    );
    ensure_arrangements(&mut org);
    org
}

/// Give every session of `org` that has none an empty arrangement: a first
/// start and an import, before the records reach the store. A session a
/// command creates gets its arrangement from core in the same transition.
pub(crate) fn ensure_arrangements(org: &mut Org) {
    org.ensure_arrangements(&mut OsKeys);
}

impl ServerState {
    /// The organization records.
    #[must_use]
    pub const fn org(&self) -> &Org {
        self.sessions.registry.org()
    }

    /// The server run this state stamps on new activations: the bytes of
    /// the wire instance token (ADR-0109), so both name the same run.
    #[must_use]
    pub const fn instance_id(&self) -> InstanceId {
        InstanceId::from_bytes(*self.idspace.instance().as_bytes())
    }

    /// Replace the organization and its store wholesale, at startup. Every
    /// record gets a fresh handle; wire-id bridges are the caller's.
    /// `loaded` says the records came from the store itself.
    pub(crate) fn install_org(&mut self, store: Box<dyn OrgStore>, mut org: Org, loaded: bool) {
        org.set_instance(self.instance_id());
        self.sessions.install(org);
        self.org.store = store;
        self.org.loaded = loaded;
    }

    /// Swap in another store, keeping the records, to inject write failures.
    #[cfg(test)]
    pub(crate) fn set_org_store(&mut self, store: Box<dyn OrgStore>) {
        self.org.store = store;
    }

    // Creation and activation reports live in `create` and `activation`.
}

#[cfg(test)]
mod creation_bounds;
mod lifecycle;

#[cfg(test)]
mod tests;
