use phux_core::PrincipalId;
use phux_core::ids::ResourceId;
use phux_protocol::ids::LeaseEpoch;
use phux_protocol::wire::frame::AgentEvent;

use super::{ClientId, LeaseTable, ServerState};

impl ServerState {
    /// The local input-lease ledger (ADR-0033), read-only: every lease
    /// change journals `LeaseChanged`, so grants and releases stay on
    /// `ServerState`.
    #[must_use]
    pub(crate) const fn leases(&self) -> &LeaseTable {
        &self.leases
    }

    /// Grant `pane`'s input lease to `client` (ADR-0033), returning the prior
    /// holder if the lease was already held (a `Seize` preemption). A change
    /// of holder opens a new epoch and journals `LeaseChanged` (ADR-0163 §7).
    /// Precedence is the caller's: see [`Self::lease_protected_from`].
    pub(crate) fn set_input_lease(
        &mut self,
        terminal: ResourceId,
        client: ClientId,
    ) -> Option<ClientId> {
        let prior = self.leases.acquire(terminal, client);
        if prior != Some(client) {
            self.journal_lease_changed(terminal, Some(client), Some(client));
        }
        prior
    }

    /// Release the lease if `client` holds it; `true` if released, which
    /// opens a new epoch and journals `LeaseChanged` with no holder.
    pub(crate) fn release_input_lease(&mut self, terminal: ResourceId, client: ClientId) -> bool {
        let released = self.leases.release(terminal, client);
        if released {
            self.journal_lease_changed(terminal, None, Some(client));
        }
        released
    }

    /// Hand `terminal`'s lease to the principal `client` acts as, so it
    /// outlives `client`'s connection (a `phux take --ttl`): any connection
    /// of that principal may type and give it back.
    pub(crate) fn pin_input_lease(&mut self, terminal: ResourceId, client: ClientId) {
        let taker = crate::policy::WatchedConnection {
            client,
            grant: self
                .connection_grant(client)
                .cloned()
                .unwrap_or_else(crate::policy::ConnectionGrant::owner),
            bearer: self.bearer_admission(client).cloned(),
        };
        self.leases.pin(terminal, taker);
    }

    /// Every lease that outlives its connection on a grant the revocation
    /// watcher must re-judge (see [`Self::watched_connections`]), as its
    /// taker.
    #[must_use]
    pub(crate) fn watched_leases(&self) -> Vec<crate::policy::WatchedConnection> {
        self.leases
            .pinned()
            .filter(|(_, taker)| !taker.grant.is_owner() || taker.bearer.is_some())
            .map(|(_, taker)| taker.clone())
            .collect()
    }

    /// Release, as the server, every lease `principal` holds past its
    /// connections: its credential was revoked. The panes released.
    pub(crate) fn release_principal_leases(&mut self, principal: &PrincipalId) -> Vec<ResourceId> {
        let panes: Vec<_> = self
            .leases
            .pinned()
            .filter(|(_, taker)| taker.grant.principal() == principal)
            .map(|(pane, _)| pane)
            .collect();
        for pane in &panes {
            // The lease's TTL goes with it.
            self.refresh_input_lease_expiry(*pane, false);
            self.expire_input_lease(*pane);
        }
        panes
    }

    /// Whether someone else's lease on `terminal` keeps `client`'s input
    /// out: another connection holds it, and it is not a lease of
    /// `client`'s principal.
    #[must_use]
    pub(crate) fn input_blocked(&self, terminal: ResourceId, client: ClientId) -> bool {
        self.leases.blocked(terminal, client)
            && self
                .leases
                .principal(terminal)
                .is_none_or(|taker| *taker.grant.principal() != self.actor_for(client).principal)
    }

    /// `client`'s `RELEASE_INPUT`: release `terminal`'s lease if it is
    /// `client`'s own (see [`Self::input_blocked`]). `Ok(false)` when nobody
    /// holds it; `Err` when someone else does, which `give` must not hide.
    pub(crate) fn give_input_lease(
        &mut self,
        terminal: ResourceId,
        client: ClientId,
    ) -> Result<bool, ()> {
        let Some(holder) = self.leases.holder(terminal) else {
            return Ok(false);
        };
        if self.input_blocked(terminal, client) {
            return Err(());
        }
        self.leases.release(terminal, holder);
        self.journal_lease_changed(terminal, None, Some(client));
        Ok(true)
    }

    /// Release `terminal`'s lease whoever holds it, as the server (a TTL
    /// expiry); the holder it took the lease from, if any.
    pub(crate) fn expire_input_lease(&mut self, terminal: ResourceId) -> Option<ClientId> {
        let holder = self.leases.holder(terminal)?;
        if self.leases.release(terminal, holder) {
            self.journal_lease_changed(terminal, None, None);
        }
        Some(holder)
    }

    /// Release every local lease `client`'s connection holds (its detach;
    /// a principal's lease stays), each in a new epoch with `LeaseChanged`
    /// journaled, and drop its satellite leases.
    /// Both ledgers clear in this one call, or a pane is left that nobody
    /// can type into.
    pub(super) fn release_all_input_leases(&mut self, client: ClientId) {
        for pane in self.leases.release_all_for(client) {
            self.journal_lease_changed(pane, None, Some(client));
        }
        self.federation.release_satellite_leases_for(client);
    }

    /// `terminal`'s current input-lease epoch (ADR-0163 §7): `0` before the
    /// first grant, then one more per change of holder.
    #[must_use]
    pub(crate) fn input_lease_epoch(&self, terminal: ResourceId) -> LeaseEpoch {
        LeaseEpoch::new(self.leases.epoch(terminal))
    }

    /// Human precedence (ADR-0163 §6): whether `terminal`'s lease is held by
    /// a human principal and `client` acts as a non-human one, so `client`
    /// may not take it, however deliberately it asks. A human's takeover is
    /// never protected against, and an agent may still take a free lease or
    /// one another agent holds.
    #[must_use]
    pub(crate) fn lease_protected_from(&self, terminal: ResourceId, client: ClientId) -> bool {
        self.leases.holder(terminal).is_some_and(|holder| {
            // A principal's lease outlives the connection whose grant said
            // what kind it is.
            let held_by = self
                .leases
                .principal(terminal)
                .map_or_else(|| self.principal_kind(holder), |taker| taker.grant.kind());
            holder != client && held_by.is_human() && !self.principal_kind(client).is_human()
        })
    }

    /// Whether someone else's lease pauses `client`'s input to `document`:
    /// a lease on it or on any other child of its pane, since an app's tree
    /// and surface drive the same app (`docs/authority.md#handing-off`).
    #[must_use]
    pub(crate) fn document_input_blocked(&self, document: ResourceId, client: ClientId) -> bool {
        let siblings = self
            .registry()
            .resource(document)
            .and_then(|record| record.parent)
            .map_or_default(|pane| self.registry().children(pane));
        std::iter::once(document)
            .chain(siblings)
            .any(|id| self.input_blocked(id, client))
    }

    /// The kind of principal `client` acts as: its grant's, or a person for
    /// a connection with none, which [`Self::actor_for`] attributes to the
    /// owner.
    fn principal_kind(&self, client: ClientId) -> phux_core::actor::PrincipalKind {
        self.connection_grant(client).map_or(
            phux_core::actor::PrincipalKind::Human,
            crate::policy::ConnectionGrant::kind,
        )
    }

    /// Open a lease epoch's record: journal `LeaseChanged` for `terminal`
    /// with its new epoch and `holder`, attributed to `actor` (`None` when
    /// the server changed it).
    fn journal_lease_changed(
        &mut self,
        terminal: ResourceId,
        holder: Option<ClientId>,
        actor: Option<ClientId>,
    ) {
        let epoch = self.input_lease_epoch(terminal);
        let Some(resource) = self
            .registry()
            .resource_key(terminal)
            .and_then(crate::org_wire::resource_key)
        else {
            return;
        };
        let wire = self.idspace.intern_resource(terminal);
        crate::audit::emit(
            crate::audit::Kind::InputLease,
            actor.map_or_else(crate::audit::AuditActor::server, |actor| {
                self.audit_actor(actor)
            }),
            if holder.is_some() { "take" } else { "give" },
            Some(crate::audit::terminal_selector(&wire)),
            crate::audit::Outcome::Allowed,
            serde_json::json!({ "epoch": epoch.get(), "client": actor.map(|actor| actor.0) }),
        );
        let holder = holder.map(|holder| self.clients.actor_ref(holder));
        let record = super::EventRecord::new(
            Some(wire),
            AgentEvent::LeaseChanged {
                resource,
                epoch,
                holder,
            },
        )
        .with_actor(actor);
        let _ = self.record_and_fanout(record);
    }

    /// Invalidate `terminal`'s expiry generation and, when `scheduled`, mint
    /// a fresh one for a new timer. Called in the same lock scope as the
    /// lease change.
    pub(crate) fn refresh_input_lease_expiry(
        &mut self,
        terminal: ResourceId,
        scheduled: bool,
    ) -> Option<u64> {
        self.leases.refresh_expiry(terminal, scheduled)
    }

    /// Store the spawned timer's abort handle if still current; `false`
    /// tells the caller to abort it.
    #[must_use]
    pub(crate) fn attach_input_lease_expiry_abort(
        &mut self,
        terminal: ResourceId,
        generation: u64,
        abort: tokio::task::AbortHandle,
    ) -> bool {
        self.leases.attach_expiry_abort(terminal, generation, abort)
    }

    /// Clear expiry tracking without aborting (the timer's own firing).
    pub(crate) fn clear_input_lease_expiry(&mut self, terminal: ResourceId) {
        self.leases.clear_expiry(terminal);
    }
}

#[cfg(test)]
mod tests;
