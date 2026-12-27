//! Held actions awaiting approval (ADR-0128, `docs/agents.md#safety`):
//! the pending table, its server-owned `phux.approval/v1/<id>`
//! records, and the two journaled events.
//!
//! Opening, deciding, expiring, and withdrawing an approval each run in one
//! critical section of the state lock, so the table, the record, and the
//! event always agree. Whichever of them takes an id from the table first is
//! the only one that ends it: that is what makes an approval single-use.

use std::collections::HashMap;

use phux_protocol::ids::ApprovalId;
use phux_protocol::wire::frame::{ApprovalOutcome, Command};
use tokio::sync::oneshot;

use super::config::ApprovalLimits;
use super::{ClientId, ServerState};

/// A decision on one held action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Run the held command once, as the requester.
    Approve,
    /// Refuse it.
    Deny,
    /// The Terminal it names was reaped: refuse it ("terminal gone").
    TerminalGone,
    /// Nobody decided within the TTL: refuse it ("approval expired").
    Expired,
}

impl Decision {
    /// The journaled outcome this decision ends an approval with.
    #[must_use]
    pub const fn outcome(self) -> ApprovalOutcome {
        match self {
            Self::Approve => ApprovalOutcome::Approved,
            Self::Deny => ApprovalOutcome::Denied,
            Self::TerminalGone => ApprovalOutcome::Withdrawn,
            Self::Expired => ApprovalOutcome::Expired,
        }
    }
}

/// One held command awaiting a decision.
#[derive(Debug)]
pub(crate) struct PendingApproval {
    /// The connection whose command is held.
    pub requester: ClientId,
    /// The held command, verbatim.
    pub command: Command,
    /// The waiters that run or refuse the command: the one that held it,
    /// then any identical keyed request that joined it.
    waiters: Vec<oneshot::Sender<Decision>>,
}

/// The pending approvals and their bounds.
#[derive(Debug)]
pub(super) struct ApprovalTable {
    pending: HashMap<ApprovalId, PendingApproval>,
    /// How many of `pending` each requester holds, kept beside the table so
    /// the per-connection bound costs no scan.
    held: HashMap<ClientId, u32>,
    /// The TTL and pending bounds, fixed at construction.
    limits: ApprovalLimits,
}

impl ApprovalTable {
    /// An empty table bounded by `limits`.
    pub(super) fn new(limits: ApprovalLimits) -> Self {
        Self {
            pending: HashMap::new(),
            held: HashMap::new(),
            limits,
        }
    }
}

impl ServerState {
    /// Replace the approval bounds (TTL, per-connection and total pending)
    /// after construction.
    #[cfg(test)]
    pub(crate) const fn set_approval_limits(
        &mut self,
        ttl: Duration,
        max_pending: u32,
        max_total: u32,
    ) {
        self.approvals.limits = ApprovalLimits {
            ttl,
            max_pending,
            max_total,
        };
    }

    /// The held action `id` names, while it awaits a decision.
    #[must_use]
    pub(crate) fn pending_approval(&self, id: ApprovalId) -> Option<&PendingApproval> {
        self.approvals.pending.get(&id)
    }

    /// Every pending approval's id, in no particular order.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn pending_approval_ids(&self) -> Vec<ApprovalId> {
        self.approvals.pending.keys().copied().collect()
    }

    /// How many holds and joined waiters `requester` counts against its
    /// per-connection bound.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn approvals_held_by(&self, requester: ClientId) -> u32 {
        self.held_by(requester)
    }
}
