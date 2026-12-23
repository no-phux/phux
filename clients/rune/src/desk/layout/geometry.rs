//! Window-owned ratios. Shared arrangement readers and writers stay canonical.
//!
//! The window holds ratios for each session it has shown, not only the one on
//! screen: showing another session sets the first one's aside, and showing it
//! again takes them up where they were. Only a replaced link (runtime,
//! connection, server or route), a replaced arrangement or a session that is
//! gone drops them.

use std::sync::{Arc, Weak};

use phux_client_core::layout::{
    ArrangementDoc, ClientGeometry, LayoutNode, TopologySnapshot, TopologyToken,
};
use phux_client_runtime::{
    Client,
    control::{ControlPlane, Status},
    publication::Publication,
};
use phux_protocol::ids::{ArrangementKey, Revision, SessionKey};

use crate::desk::Desk;

#[derive(Debug, Default)]
pub(super) struct Geometry {
    owner: Option<Owner>,
    ratios: ClientGeometry,
    observation: TopologySnapshot,
    /// The ratios of sessions this window showed before, each under the
    /// owner that recorded them, until that session is shown again.
    away: Vec<(Owner, ClientGeometry)>,
}

/// Numeric handles alone cannot distinguish a replacement runtime or server.
#[derive(Debug, Clone)]
pub(super) struct Owner {
    publication: Weak<Publication>,
    identity: Identity,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Identity {
    namespace: u64,
    epoch: u64,
    server: Option<Vec<u8>>,
    /// Window route generation, advanced even when a replacement reuses IDs.
    route: u64,
    /// The session's live handle: a key served again under another handle
    /// is another incarnation.
    live: u32,
    session: SessionKey,
    arrangement: ArrangementKey,
}

impl Owner {
    fn same_as(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.publication, &other.publication) && self.identity == other.identity
    }

    /// The same runtime, connection, server and route: what every session
    /// this window shows shares, and what a reconnect replaces.
    fn same_link(&self, other: &Self) -> bool {
        let (a, b) = (&self.identity, &other.identity);
        Weak::ptr_eq(&self.publication, &other.publication)
            && (a.namespace, a.epoch, a.route) == (b.namespace, b.epoch, b.route)
            && a.server == b.server
    }
}

impl Geometry {
    pub(super) const fn owned(&self) -> bool {
        self.owner.is_some()
    }

    /// How many sessions' ratios wait for their session to show again.
    #[cfg(test)]
    pub(super) const fn held_away(&self) -> usize {
        self.away.len()
    }

    pub(super) fn group_token(&self, group: [u8; 16]) -> Option<TopologyToken> {
        self.observation.group_token(group)
    }

    pub(super) fn observe(&mut self, doc: &ArrangementDoc, observation: &TopologySnapshot) {
        self.ratios.reconcile_observed(doc, observation);
        self.observation = observation.clone();
    }

    fn candidate(&self, group: [u8; 16]) -> Result<(Owner, TopologyToken), String> {
        let owner = self
            .owner
            .clone()
            .ok_or_else(|| "The geometry owner is no longer attached".to_owned())?;
        let token = self
            .group_token(group)
            .ok_or_else(|| "The tab's layout can't be matched up".to_owned())?;
        Ok((owner, token))
    }

    fn accepts_candidate(&self, owner: &Owner, group: [u8; 16], token: TopologyToken) -> bool {
        self.owner
            .as_ref()
            .is_some_and(|current| current.same_as(owner))
            && self.group_token(group) == Some(token)
    }

    pub(super) fn project(&mut self, doc: &ArrangementDoc) -> ArrangementDoc {
        self.ratios.reconcile(doc);
        self.ratios.project(doc).into_owned()
    }

    fn reconcile(&mut self, owner: Option<Owner>, doc: Option<&ArrangementDoc>) -> bool {
        let same = match (&self.owner, &owner) {
            (Some(old), Some(new)) => old.same_as(new),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.hand_over(owner);
        }
        if let Some(doc) = doc {
            self.ratios.reconcile(doc);
        }
        !same
    }

    /// Set the leaving owner's ratios aside and take up the arriving one's.
    /// With no owner nothing is held on screen: no document can be projected
    /// with ratios nobody witnesses. Ratios from another link never return.
    fn hand_over(&mut self, owner: Option<Owner>) {
        let ratios = std::mem::take(&mut self.ratios);
        if let Some(left) = self.owner.take()
            && !ratios.is_empty()
        {
            self.away.push((left, ratios));
        }
        self.observation = TopologySnapshot::default();
        if let Some(arriving) = &owner {
            self.away.retain(|(held, _)| held.same_link(arriving));
            if let Some(at) = self
                .away
                .iter()
                .position(|(held, _)| held.same_as(arriving))
            {
                self.ratios = self.away.swap_remove(at).1;
            }
        }
        self.owner = owner;
    }

    /// Keep only what is held under one of the owners `living` today.
    fn forget_departed(&mut self, living: &[Owner]) {
        self.away
            .retain(|(held, _)| living.iter().any(|owner| owner.same_as(held)));
    }
}

#[cfg(test)]
mod tests;

impl Desk {
    /// Reconcile at canonical reads too, so shared edits cannot skip an
    /// intervening topology merely because painting has not run yet.
    pub(super) fn reconcile_client_geometry(
        &mut self,
        owner: Option<Owner>,
        canonical: Option<(SessionKey, &ArrangementDoc, &TopologySnapshot)>,
    ) {
        let reset = self
            .connection
            .divider
            .geometry
            .reconcile(owner, canonical.map(|(_, doc, _)| doc));
        if reset {
            self.connection.divider.forget();
        }
        if let Some((session, doc, observation)) = canonical {
            self.connection
                .divider
                .reconcile_observed(session, doc, observation);
        }
    }

    /// Ratios held for a session that is gone, was served again under another
    /// handle or arrangement, or belonged to another connection go with it:
    /// what the window holds is bounded by the sessions it could show.
    pub(super) fn forget_departed_geometry(&mut self, client: &Client) {
        if self.connection.divider.geometry.away.is_empty() {
            return;
        }
        let living: Vec<Owner> = client.with_control(|control| {
            let held = self.connection.divider.geometry.away.iter();
            held.filter_map(|(owner, _)| {
                let id = &owner.identity;
                let record = control.organization().session(&id.session)?;
                self.geometry_owner(client, control, id.session, record.arrangement?)
            })
            .collect()
        });
        self.connection.divider.geometry.forget_departed(&living);
    }

    /// Read the canonical document and its identity under one runtime lock.
    /// A later HELLO must not lend its ownership to an earlier document.
    pub(super) fn geometry_document(
        &self,
        client: &Client,
        session: SessionKey,
    ) -> Option<(Option<Owner>, Revision, ArrangementDoc, TopologySnapshot)> {
        client.with_control(|control| {
            let (arrangement, revision, doc, _, observation) = control
                .organization()
                .arrangement_document_observed(&session)?;
            let owner = self.geometry_owner(client, control, session, arrangement);
            Some((owner, revision, doc, observation))
        })
    }

    /// Presentation/resize only: never submit this projection as a shared edit.
    pub(in crate::desk) fn effective_arrangement(
        &mut self,
        client: &Client,
    ) -> Option<(SessionKey, ArrangementDoc)> {
        let (held, doc) = self.arrangement(client)?;
        Some((held.session, self.connection.divider.geometry.project(&doc)))
    }

    /// Commit ratios to this window, not to an arrangement operation/receipt.
    pub(in crate::desk) fn record_client_geometry(
        &mut self,
        client: &Client,
        group: [u8; 16],
        resized_tree: &LayoutNode,
    ) -> Result<bool, String> {
        // The candidate belongs to the incumbent projection, not an owner
        // the first read below might newly adopt after a reconnect.
        let (owner, token) = self.connection.divider.geometry.candidate(group)?;
        let (session, _) = self
            .effective_arrangement(client)
            .ok_or_else(|| "The current arrangement is unavailable".to_owned())?;
        let (_, canonical) = self
            .arrangement(client)
            .filter(|(held, _)| held.session == session)
            .ok_or_else(|| "The geometry session changed".to_owned())?;
        if !self
            .connection
            .divider
            .geometry
            .accepts_candidate(&owner, group, token)
        {
            return Err("The tab's layout changed meanwhile".to_owned());
        }
        let changed = self
            .connection
            .divider
            .geometry
            .ratios
            .record(&canonical, group, resized_tree)
            .map_err(|error| error.to_string())?;
        self.refresh_layout(client);
        self.fit();
        Ok(changed)
    }

    fn geometry_owner(
        &self,
        client: &Client,
        control: &ControlPlane,
        session: SessionKey,
        arrangement: ArrangementKey,
    ) -> Option<Owner> {
        if !self.connection.owns_client(client) || self.connection.status != Status::Attached {
            return None;
        }
        if control.status() != Status::Attached {
            return None;
        }
        // The session on screen, which a switch under way leaves behind the
        // selected one for a few frames: its ratios stay while it shows.
        let live = control.organization().session(&session)?.live?.get();
        Some(Owner {
            publication: Arc::downgrade(client.publication()),
            identity: Identity {
                namespace: self.connection.namespace(),
                epoch: control.connection_epoch(),
                server: control.server().map(|server| server.id.clone()),
                route: self.link.server,
                live,
                session,
                arrangement,
            },
        })
    }
}
