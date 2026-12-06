//! Window-owned ratios. Shared arrangement readers and writers stay canonical.

use std::sync::{Arc, Weak};

use phux_client_core::layout::{
    ArrangementDoc, ClientGeometry, LayoutNode, TopologySnapshot, TopologyToken,
};
use phux_client_runtime::{
    Client,
    control::{ControlPlane, Status},
    publication::Publication,
};
use phux_protocol::ids::{ArrangementKey, SessionId, SessionKey};

use crate::desk::Desk;

#[derive(Debug, Default)]
pub(super) struct Geometry {
    owner: Option<Owner>,
    ratios: ClientGeometry,
    observation: TopologySnapshot,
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
    selected: u32,
    session: SessionKey,
    arrangement: ArrangementKey,
}

impl Owner {
    fn same_as(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.publication, &other.publication) && self.identity == other.identity
    }
}

impl Geometry {
    pub(super) const fn owned(&self) -> bool {
        self.owner.is_some()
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
            .ok_or_else(|| "The geometry group has no continuity evidence".to_owned())?;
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
            self.ratios.clear();
            self.observation = TopologySnapshot::default();
            self.owner = owner;
        }
        if let Some(doc) = doc {
            self.ratios.reconcile(doc);
        } else {
            self.ratios.clear();
            self.observation = TopologySnapshot::default();
        }
        !same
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

    /// Read the canonical document and its identity under one runtime lock.
    /// A later HELLO must not lend its ownership to an earlier document.
    pub(super) fn geometry_document(
        &self,
        client: &Client,
        session: SessionKey,
    ) -> Option<(Option<Owner>, ArrangementDoc, TopologySnapshot)> {
        client.with_control(|control| {
            let (arrangement, _, doc, _, observation) = control
                .organization()
                .arrangement_document_observed(&session)?;
            let owner = self.geometry_owner(client, control, session, arrangement);
            Some((owner, doc, observation))
        })
    }

    /// Presentation/resize only: never submit this projection as a shared edit.
    pub(in crate::desk) fn effective_arrangement(
        &mut self,
        client: &Client,
    ) -> Option<(SessionKey, ArrangementDoc)> {
        let (session, doc) = self.arrangement(client)?;
        Some((session, self.connection.divider.geometry.project(&doc)))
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
            .filter(|(key, _)| *key == session)
            .ok_or_else(|| "The geometry session changed".to_owned())?;
        if !self
            .connection
            .divider
            .geometry
            .accepts_candidate(&owner, group, token)
        {
            return Err("The geometry owner or group continuity changed".to_owned());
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
        let selected = control.selected_session()?;
        let record = control.organization().session(&session)?;
        if record.live.map(SessionId::get) != Some(selected) {
            return None;
        }
        Some(Owner {
            publication: Arc::downgrade(client.publication()),
            identity: Identity {
                namespace: self.connection.namespace(),
                epoch: control.connection_epoch(),
                server: control.server().map(|server| server.id.clone()),
                route: self.link.server,
                selected,
                session,
                arrangement,
            },
        })
    }
}
