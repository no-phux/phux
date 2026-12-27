//! The organization registry and its per-session ledgers: last-touch order
//! (for `AttachTarget::Last`), the two `defaults.cwd-inheritance` ledgers,
//! and the sessions a commit deleted whose clients still await a detach.
//! Records change only through [`super::ServerState::commit`]; this table
//! holds what is not a record. Everything is `pub(super)` and sync.

use std::collections::HashMap;
use std::path::PathBuf;

use phux_core::ids::{ResourceId, SessionId};
use phux_core::registry::Registry;
use phux_core::resource::ResourceKind;

/// The registry plus its per-session ledgers.
#[derive(Debug)]
pub(crate) struct SessionTable {
    /// Every session and resource record with its live handle.
    /// `pub(super)` for disjoint-field borrows; read outside `state` via
    /// `ServerState::registry`.
    pub(super) registry: Registry,
    /// Per-session last-touch stamps resolving `AttachTarget::Last` (only
    /// the order matters).
    last_touched: HashMap<SessionId, u64>,
    /// Next last-touch stamp: monotonic, saturating (a wrap would reorder
    /// `Last`).
    next_touch_timestamp: u64,
    /// Frozen creation directory per session (`session-root` policy).
    roots: HashMap<SessionId, PathBuf>,
    /// Latest cwd per session (`last-cwd-per-window` policy, which names the
    /// session's one view now that windows are gone).
    last_cwd: HashMap<SessionId, PathBuf>,
    /// Sessions a commit deleted whose clients still await
    /// `DETACHED { SESSION_KILLED }`.
    killed_pending: Vec<SessionId>,
    /// The same records as the 2.0 block model has them, only to compare. It is
    /// here because it is replaced whenever the registry is.
    pub(super) blocks: super::blocks::Beside,
}

impl SessionTable {
    /// Build a table over `registry` with the last-touch clock at `1`.
    #[must_use]
    pub(super) fn new(registry: Registry) -> Self {
        Self {
            blocks: super::blocks::Beside::start(registry.org()),
            registry,
            last_touched: HashMap::new(),
            next_touch_timestamp: 1,
            roots: HashMap::new(),
            last_cwd: HashMap::new(),
            killed_pending: Vec::new(),
        }
    }

    /// Replace every record. Each gets a fresh handle.
    pub(super) fn install(&mut self, org: phux_core::Org) {
        self.registry = Registry::new(org);
        self.blocks = super::blocks::Beside::start(self.registry.org());
    }

    /// Change records without a request, as only a test does.
    #[cfg(test)]
    pub(crate) fn rewrite(&mut self, transition: &phux_core::Transition) {
        let _ = self.registry.commit(transition);
        self.blocks = super::blocks::Beside::start(self.registry.org());
    }

    // -- last-touch ordering -------------------------------------------

    /// Most-recently-touched live session, if any. Resolves
    /// `AttachTarget::Last`.
    #[must_use]
    pub(crate) fn most_recently_touched(&self) -> Option<SessionId> {
        self.last_touched
            .iter()
            .filter(|(sid, _)| self.registry.session(**sid).is_some())
            .max_by_key(|(_, touched_at)| *touched_at)
            .map(|(sid, _)| *sid)
    }

    // -- session lookup -------------------------------------------------

    /// The [`SessionId`] named `name`.
    pub(crate) fn find_by_name(&self, name: &str) -> Option<SessionId> {
        self.registry.session_by_name(name)
    }

    /// `session`'s Terminal members, in membership order.
    #[must_use]
    pub(crate) fn terminal_members(&self, session: SessionId) -> Vec<ResourceId> {
        self.registry
            .members(session)
            .into_iter()
            .filter(|id| {
                self.registry
                    .resource(*id)
                    .is_some_and(|r| r.kind == ResourceKind::Terminal)
            })
            .collect()
    }

    // -- cwd-inheritance ledgers (phux-nyx) -----------------------------

    // -- teardown -------------------------------------------------------

    // -- graceful-upgrade round trip (ADR-0032) -------------------------
}
