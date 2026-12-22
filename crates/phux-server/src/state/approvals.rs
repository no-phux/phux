//! Held actions awaiting approval (ADR-0128, `docs/agents.md#safety`):
//! the pending table, its server-owned `phux.approval/v1/<id>`
//! records, and the two journaled events.
//!
//! Opening, deciding, expiring, and withdrawing an approval each run in one
//! critical section of the state lock, so the table, the record, and the
//! event always agree. Whichever of them takes an id from the table first is
//! the only one that ends it: that is what makes an approval single-use.

use std::collections::HashMap;
use std::time::Duration;

use phux_core::SessionKey;
use phux_protocol::ids::{ApprovalId, ResourceId as WireResourceId};
use phux_protocol::wire::frame::{
    ActorRef, AgentEvent, ApprovalOutcome, Command, Scope, TerminalSignal,
};
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

use super::config::ApprovalLimits;
use super::{ClientId, EventRecord, ServerState};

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
pub struct PendingApproval {
    /// The connection whose command is held.
    pub requester: ClientId,
    /// The held command, verbatim.
    pub command: Command,
    /// The waiters that run or refuse the command: the one that held it,
    /// then any identical keyed request that joined it.
    waiters: Vec<oneshot::Sender<Decision>>,
}

impl PendingApproval {
    /// Hand `decision` to every waiter. A waiter that is gone (its
    /// connection closed) is owed nothing.
    pub fn deliver(self, decision: Decision) {
        for waiter in self.waiters {
            let _ = waiter.send(decision);
        }
    }
}

/// A newly held action, as the requester's waiter needs it.
#[derive(Debug)]
pub(crate) struct OpenedApproval {
    /// The approval's id.
    pub id: ApprovalId,
    /// Where the decision arrives. Closed without a value when the
    /// approval is withdrawn.
    pub decision: oneshot::Receiver<Decision>,
    /// How long the approval waits before it expires.
    pub ttl: Duration,
    /// The sessions the command ends through its panes, as its record shows
    /// them. Approved after a pane moved, it must not end another.
    pub ends: Vec<SessionKey>,
}

/// Why an action could not be held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HoldRefusal {
    /// The requester already holds `defaults.approval-max-pending` actions.
    TooManyPending,
    /// The server already holds `defaults.approval-max-pending-total`.
    ServerFull,
    /// The operating system's CSPRNG could not mint an id.
    NoRandomness,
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
    pub fn pending_approval(&self, id: ApprovalId) -> Option<&PendingApproval> {
        self.approvals.pending.get(&id)
    }

    /// How many held actions await a decision.
    #[must_use]
    pub(crate) fn pending_approval_count(&self) -> usize {
        self.approvals.pending.len()
    }

    /// Every pending approval's id, in no particular order.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn pending_approval_ids(&self) -> Vec<ApprovalId> {
        self.approvals.pending.keys().copied().collect()
    }

    /// Hold `command` for `requester`: mint an id, write its record, and
    /// journal `approval_requested` with the requester as actor.
    pub(crate) fn open_approval(
        &mut self,
        requester: ClientId,
        command: &Command,
    ) -> Result<OpenedApproval, HoldRefusal> {
        if self.approvals.pending.len() >= self.approvals.limits.max_total as usize {
            return Err(HoldRefusal::ServerFull);
        }
        if self.held_by(requester) >= self.approvals.limits.max_pending {
            return Err(HoldRefusal::TooManyPending);
        }
        let id = self.mint_approval_id()?;
        let ttl = if matches!(command, Command::Credentials { .. }) {
            self.approvals.limits.ttl.min(Duration::from_secs(120))
        } else {
            self.approvals.limits.ttl
        };
        let provider = match command {
            Command::Credentials {
                op: phux_protocol::credentials::CredentialOp::Request(request),
            } => self
                .credentials
                .provider(&request.provider)
                .map(|client| self.clients.actor_ref(client)),
            _ => None,
        };
        let ends = crate::policy::sessions_ended_through_panes(self, command);
        let record = approval_record(
            &self.clients.actor_ref(requester),
            id,
            command,
            &ends,
            ttl,
            provider.as_ref(),
        );
        let _ = self.metadata_set(&Scope::Global, &id.record_key(), record);
        let (sender, decision) = oneshot::channel();
        self.approvals.pending.insert(
            id,
            PendingApproval {
                requester,
                command: command.clone(),
                waiters: vec![sender],
            },
        );
        *self.approvals.held.entry(requester).or_default() += 1;
        self.record_and_fanout(
            EventRecord::new(sole_terminal(command), AgentEvent::ApprovalRequested { id })
                .with_actor(Some(requester)),
        );
        crate::push::on_approval(self, sole_terminal(command).as_ref(), &id.to_string());
        crate::audit::emit(
            crate::audit::Kind::ApprovalHeld,
            self.audit_actor(requester),
            crate::audit::command_name(command),
            crate::audit::command_target(command),
            crate::audit::Outcome::Held,
            json!({ "id": id.to_string(), "client": requester.0 }),
        );
        Ok(OpenedApproval {
            id,
            decision,
            ttl,
            ends,
        })
    }

    /// Join an identical keyed request (same requester, command, and
    /// `operation_id`) to its pending hold: one approval, one execution
    /// (ADR-0128). `Ok(None)` if unkeyed or unmatched. A joined waiter counts
    /// against the pending bound until [`Self::release_joined`].
    pub(crate) fn join_approval(
        &mut self,
        requester: ClientId,
        command: &Command,
    ) -> Result<Option<(ApprovalId, oneshot::Receiver<Decision>)>, HoldRefusal> {
        if command.idempotency_key().is_none() {
            return Ok(None);
        }
        let held = self.held_by(requester);
        let max_pending = self.approvals.limits.max_pending;
        let Some((&id, pending)) = self
            .approvals
            .pending
            .iter_mut()
            .find(|(_, pending)| pending.requester == requester && pending.command == *command)
        else {
            return Ok(None);
        };
        if held >= max_pending {
            return Err(HoldRefusal::TooManyPending);
        }
        let (sender, decision) = oneshot::channel();
        pending.waiters.push(sender);
        *self.approvals.held.entry(requester).or_default() += 1;
        Ok(Some((id, decision)))
    }

    /// Release a joined waiter's count (see [`Self::join_approval`]).
    pub(crate) fn release_joined(&mut self, requester: ClientId) {
        self.forget_hold(requester);
    }

    /// How many holds and joined waiters `requester` counts against its
    /// per-connection bound.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn approvals_held_by(&self, requester: ClientId) -> u32 {
        self.held_by(requester)
    }

    /// End approval `id` with `outcome`: remove it, delete its record, and
    /// journal `approval_decided` with `decider` as actor. `None` when it was
    /// no longer pending, so only the first caller ends it.
    pub(crate) fn close_approval(
        &mut self,
        id: ApprovalId,
        outcome: ApprovalOutcome,
        decider: Option<ClientId>,
    ) -> Option<PendingApproval> {
        let pending = self.approvals.pending.remove(&id)?;
        self.forget_hold(pending.requester);
        let _ = self.metadata_delete(&Scope::Global, &id.record_key());
        self.record_and_fanout(
            EventRecord::new(
                sole_terminal(&pending.command),
                AgentEvent::ApprovalDecided { id, outcome },
            )
            .with_actor(decider),
        );
        let (audited, ended) = match outcome {
            ApprovalOutcome::Approved => (crate::audit::Outcome::Approved, "approved"),
            ApprovalOutcome::Denied => (crate::audit::Outcome::Rejected, "denied"),
            ApprovalOutcome::Expired => (crate::audit::Outcome::Rejected, "expired"),
            ApprovalOutcome::Withdrawn => (crate::audit::Outcome::Rejected, "withdrawn"),
        };
        crate::audit::emit(
            crate::audit::Kind::ApprovalDecided,
            decider.map_or_else(crate::audit::AuditActor::server, |decider| {
                self.audit_actor(decider)
            }),
            crate::audit::command_name(&pending.command),
            crate::audit::command_target(&pending.command),
            audited,
            json!({ "id": id.to_string(), "ended": ended, "requester": pending.requester.0 }),
        );
        Some(pending)
    }

    /// Withdraw every action `requester` holds: its connection closed, so
    /// nothing runs and nobody is owed a result. Returns how many.
    pub(crate) fn withdraw_approvals(&mut self, requester: ClientId) -> usize {
        let ids: Vec<ApprovalId> = self
            .approvals
            .pending
            .iter()
            .filter(|(_, pending)| pending.requester == requester)
            .map(|(id, _)| *id)
            .collect();
        for id in &ids {
            let _ = self.close_approval(*id, ApprovalOutcome::Withdrawn, None);
        }
        ids.len()
    }

    fn held_by(&self, requester: ClientId) -> u32 {
        self.approvals.held.get(&requester).copied().unwrap_or(0)
    }

    fn forget_hold(&mut self, requester: ClientId) {
        let Some(count) = self.approvals.held.get_mut(&requester) else {
            return;
        };
        *count = count.saturating_sub(1);
        if *count == 0 {
            self.approvals.held.remove(&requester);
        }
    }

    /// Withdraw every action naming a reaped `terminal` (ADR-0128), whole
    /// batches included, journaled before the close.
    pub(crate) fn withdraw_approvals_naming(&mut self, terminal: &WireResourceId) {
        let ids: Vec<ApprovalId> = self
            .approvals
            .pending
            .iter()
            .filter(|(_, pending)| {
                crate::policy::held_terminals(&pending.command).any(|held| held == terminal)
            })
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            if let Some(pending) = self.close_approval(id, ApprovalOutcome::Withdrawn, None) {
                pending.deliver(Decision::TerminalGone);
            }
        }
    }

    /// A fresh unguessable id from the OS CSPRNG.
    fn mint_approval_id(&self) -> Result<ApprovalId, HoldRefusal> {
        for _ in 0..4 {
            let mut bytes = [0_u8; 16];
            getrandom::fill(&mut bytes).map_err(|_| HoldRefusal::NoRandomness)?;
            let fresh =
                ApprovalId::new(bytes).filter(|id| !self.approvals.pending.contains_key(id));
            if let Some(id) = fresh {
                return Ok(id);
            }
        }
        Err(HoldRefusal::NoRandomness)
    }
}

/// The record `phux.approval/v1/<id>` holds (`docs/agents.md#safety`).
fn approval_record(
    requester: &ActorRef,
    id: ApprovalId,
    command: &Command,
    ends: &[SessionKey],
    ttl: Duration,
    provider: Option<&ActorRef>,
) -> Vec<u8> {
    let requested_at_ms = super::now_unix_ms();
    let ttl_ms = u64::try_from(ttl.as_millis()).unwrap_or(u64::MAX);
    let mut record = json!({
        "schema_version": 1,
        "id": id.to_string(),
        "requester": actor_json(requester),
        "method": crate::audit::command_name(command),
        "subjects": subjects(command, ends),
        "requested_at_ms": requested_at_ms,
        "expires_at_ms": requested_at_ms.saturating_add(ttl_ms),
    });
    if let Command::SignalTerminal { signal, .. } = command {
        record["signal"] = Value::from(signal_name(*signal));
    }
    if let Command::Credentials {
        op: phux_protocol::credentials::CredentialOp::Request(request),
    } = command
        && let Some(provider) = provider
    {
        record["credential"] = json!({ "request": request, "provider": actor_json(provider) });
    }
    serde_json::to_vec(&record).unwrap_or_default()
}

fn actor_json(actor: &ActorRef) -> Value {
    let mut out = Map::new();
    out.insert("client".to_owned(), Value::from(actor.client.get()));
    if let Some(credential) = &actor.credential_id {
        out.insert("credential_id".to_owned(), Value::from(credential.clone()));
    }
    if let Some(name) = &actor.client_name {
        out.insert("client_name".to_owned(), Value::from(name.clone()));
    }
    Value::Object(out)
}

/// The subjects the held command names, in the registry selector grammar
/// (`terminal:3`, `terminal:<host>/3`, `session:<key>`, `resource:<key>`,
/// `global`), or `session:<name>` for a forced detach of one session. The
/// sessions it `ends` come before the panes it closes.
fn subjects(command: &Command, ends: &[SessionKey]) -> Vec<String> {
    match command {
        Command::DetachClients {
            session: Some(name),
        } => return vec![format!("session:{name}")],
        Command::SessionDelete { session, .. } | Command::SessionKill { session, .. } => {
            return vec![format!("session:{session}")];
        }
        Command::ResourceRemove { resource, .. } => return vec![format!("resource:{resource}")],
        _ => {}
    }
    let ended = (ends.iter())
        .filter_map(|key| crate::org_wire::session_key(*key))
        .map(|key| format!("session:{key}"));
    let terminals: Vec<String> = ended
        .chain(crate::policy::held_terminals(command).map(crate::audit::terminal_selector))
        .collect();
    if terminals.is_empty() {
        vec!["global".to_owned()]
    } else {
        terminals
    }
}

/// The one Terminal a held command names, if it names exactly one.
fn sole_terminal(command: &Command) -> Option<WireResourceId> {
    let mut named = crate::policy::held_terminals(command);
    let first = named.next()?;
    named.next().is_none().then(|| first.clone())
}

const fn signal_name(signal: TerminalSignal) -> &'static str {
    match signal {
        TerminalSignal::Interrupt => "interrupt",
        TerminalSignal::Freeze => "freeze",
        TerminalSignal::Resume => "resume",
        TerminalSignal::Terminate => "terminate",
        TerminalSignal::Kill => "kill",
    }
}
