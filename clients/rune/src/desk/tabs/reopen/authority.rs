//! Authority held by one closed tab, never upgraded by a deferred action.

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use phux_client_core::layout::{ArrangementDoc, Group, kill_pane};
use phux_client_core::org_ops::live_target;
use phux_client_runtime::{
    Client,
    control::{ControlPlane, Status},
};
use phux_protocol::ids::{OperationId, ResourceId, ResourceKind, SessionKey};
use phux_protocol::wire::frame::ResourceRecord;

use crate::desk::{connection::Connection, resources::same_execution, view_intent::ViewIntent};

#[derive(Debug)]
pub(in crate::desk::tabs) struct Closed {
    pub(super) session: SessionKey,
    pub(super) group: Group,
    pub(super) index: usize,
    terminals: Vec<ResourceId>,
    pub(super) until: f64,
    pub(super) sources: HashMap<ResourceId, ViewIntent>,
    owner: Weak<Client>,
    namespace: u64,
    server: Vec<u8>,
    epoch: u64,
    records: Vec<ResourceRecord>,
    /// Only documents explicitly dismissed before the tab close are omitted
    /// on restore. Their original records still have to be proven.
    dismissed: Vec<ResourceId>,
}

impl Closed {
    pub(super) fn capture(
        connection: &Connection,
        client: &Arc<Client>,
        session: SessionKey,
        group: Group,
        index: usize,
        terminals: Vec<ResourceId>,
        until: f64,
    ) -> Option<Self> {
        let server = connection.view_server.clone()?;
        let records = client.with_control(|control| {
            super::leaves_of(&group)
                .iter()
                .map(|id| Self::capture_record(connection, control, session, id, &terminals))
                .collect::<Option<Vec<_>>>()
        })?;
        let dismissed = records
            .iter()
            .filter(|record| record.kind.is_document())
            .filter(|record| connection.resources.dismissed.contains(&record.key))
            .filter_map(|record| record.live.clone())
            .collect();
        let sources: HashMap<_, _> = terminals
            .iter()
            .map(|id| {
                (
                    id.clone(),
                    ViewIntent::new(client, id, Some(server.clone()), connection.view_epoch),
                )
            })
            .collect();
        // Without an original source, a later reopen must not attach a new
        // execution which happens to reuse the handle.
        if !sources.values().all(ViewIntent::has_source) {
            return None;
        }
        Some(Self {
            session,
            group,
            index,
            terminals,
            until,
            sources,
            owner: Arc::downgrade(client),
            namespace: connection.namespace(),
            server,
            epoch: connection.view_epoch,
            records,
            dismissed,
        })
    }

    fn capture_record(
        connection: &Connection,
        control: &ControlPlane,
        session: SessionKey,
        id: &ResourceId,
        terminals: &[ResourceId],
    ) -> Option<ResourceRecord> {
        let record = control.organization().resource_by_live(id)?;
        if record.session != session {
            return None;
        }
        let proven = if terminals.contains(id) {
            record.kind == ResourceKind::Terminal && live_target(record).is_some()
        } else {
            // Mirrors use their existing logical record identity, including
            // the exact optional activation. This grants no terminate right.
            connection.resources.entries.get(id).is_some_and(|mirror| {
                mirror.record.session == session && same_execution(&mirror.record, record)
            })
        };
        proven.then(|| record.clone())
    }

    pub(super) fn eligible(doc: &ArrangementDoc, terminals: &[ResourceId]) -> bool {
        doc.groups.len() >= 2
            && !doc
                .slots
                .iter()
                .any(|slot| slot.strip.iter().any(|id| terminals.contains(id)))
    }

    pub(super) fn restoration_group(&self) -> Group {
        let mut group = self.group.clone();
        group.state.tree = self.dismissed.iter().fold(group.state.tree, |tree, id| {
            tree.and_then(|tree| kill_pane(&tree, id).ok().flatten())
        });
        group
    }

    fn owns_connection(&self, connection: &Connection) -> bool {
        connection.namespace() == self.namespace
            && connection.view_epoch == self.epoch
            && connection.view_server.as_deref() == Some(self.server.as_slice())
            && connection
                .client
                .as_ref()
                .is_some_and(|client| Weak::ptr_eq(&self.owner, &Arc::downgrade(client)))
    }

    pub(super) fn current(&self, connection: &Connection, control: &ControlPlane) -> bool {
        self.owns_connection(connection)
            && control.status() == Status::Attached
            && control.connection_epoch() == self.epoch
            && control.server().map(|server| server.id.as_slice()) == Some(self.server.as_slice())
            && control.organization().is_live()
            && control.organization().session(&self.session).is_some()
    }

    pub(super) fn admit(&self, connection: &Connection, control: &ControlPlane) -> Result<(), ()> {
        if !self.current(connection, control) {
            return Err(());
        }
        self.records
            .iter()
            .all(|record| {
                record
                    .live
                    .as_ref()
                    .is_some_and(|id| self.leaf_alive(control, id))
            })
            .then_some(())
            .ok_or(())
    }

    pub(super) fn hide(
        &mut self,
        connection: &Connection,
        control: &mut ControlPlane,
        shown: Option<&ResourceId>,
    ) -> Result<OperationId, ()> {
        self.admit(connection, control)?;
        let (_, _, mut doc, _) = control
            .organization()
            .arrangement_document(&self.session)
            .ok_or(())?;
        if !Self::eligible(&doc, &self.terminals) {
            return Err(());
        }
        for tab in &connection.slot_choice {
            doc.show_tab(tab);
        }
        super::super::focus_group(&mut doc, shown);
        let at = doc
            .groups
            .iter()
            .position(|group| group == &self.group)
            .ok_or(())?;
        self.index = at;
        doc.groups.remove(at);
        if doc.active > at || doc.active == doc.groups.len() {
            doc.active = doc.active.saturating_sub(1);
        }
        control
            .replace_arrangement(self.session, &doc)
            .map_err(|_| ())
    }

    pub(super) fn leaf_alive(&self, control: &ControlPlane, id: &ResourceId) -> bool {
        let Some(original) = self
            .records
            .iter()
            .find(|record| record.live.as_ref() == Some(id))
        else {
            return false;
        };
        control
            .organization()
            .resource_by_live(id)
            .is_some_and(|current| {
                current.session == original.session
                    && same_execution(original, current)
                    && control.topology().is_some_and(|topology| {
                        topology
                            .resources
                            .iter()
                            .any(|resource| &resource.id == id && resource.kind == original.kind)
                    })
            })
    }

    pub(super) fn alive(&self, control: &ControlPlane) -> Vec<ResourceId> {
        self.terminals
            .iter()
            .filter(|id| self.leaf_alive(control, id))
            .cloned()
            .collect()
    }

    pub(super) fn reopenable(&self, connection: &Connection, control: &ControlPlane) -> bool {
        // replace_arrangement preserves unresolved entries through EntryBinding.
        // A partially pruned handle tree could silently restore a replaced
        // execution. Discard that saved group instead of rewriting the binding.
        self.current(connection, control)
            && super::leaves_of(&self.group)
                .iter()
                .all(|id| self.leaf_alive(control, id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_client_core::layout::wire::{EntryBinding, HandleMap, to_protocol};
    use phux_client_core::layout::{ArrangementDoc, Slot};
    use phux_protocol::ids::{ActivationId, ArrangementKey, Revision, ServerInstance, SessionId};
    use phux_protocol::wire::frame::{
        ActivationInfo, ArrangementOwner, ArrangementValue, CommandValue, ExecState,
        OrganizationPage, SessionRecord,
    };

    fn id(n: u32) -> ResourceId {
        ResourceId::local(n)
    }

    fn arrangement() -> ArrangementKey {
        ArrangementKey::new([3; 16]).unwrap()
    }

    fn install(
        client: &Client,
        records: &[ResourceRecord],
        doc: &ArrangementDoc,
        revision: Revision,
    ) {
        let request = client
            .with_control(|control| control.fetch_arrangement(arrangement()))
            .unwrap();
        let map = HandleMap::from_pairs(
            records
                .iter()
                .map(|record| (record.key, record.live.clone())),
        );
        let document = to_protocol(doc, &map, &EntryBinding::default()).unwrap();
        crate::wire_fixture::answer(
            client,
            request,
            CommandValue::Arrangement(Box::new(ArrangementValue::new(
                arrangement(),
                ArrangementOwner::Session(records[0].session),
                revision,
                document,
            ))),
        );
    }

    fn fixture() -> (
        Arc<Client>,
        crate::desk::Desk,
        ArrangementDoc,
        Vec<ResourceRecord>,
    ) {
        let replica = crate::test_support::terminal::Replica::durable(80, 24, 3);
        let client = replica.client.clone();
        let mut desk = replica.window();
        desk.connection.shown = Some(replica.shown());
        let session = SessionKey::new([1; 16]).unwrap();
        let records: Vec<_> = (1..=3)
            .map(|n| {
                ResourceRecord::new(
                    phux_protocol::ids::ResourceKey::new([n; 16]).unwrap(),
                    session,
                    Revision::new(1),
                )
                .with_live(Some(id(u32::from(n))))
                .with_activation(Some(ActivationInfo::new(
                    ActivationId::new(1),
                    ServerInstance::new([2; 16]),
                    ExecState::Running,
                )))
            })
            .collect();
        let authority = client.organization().authority().unwrap();
        client.with_control(|control| control.refresh_organization().unwrap());
        let asked = crate::wire_fixture::outbound(&client);
        let page = OrganizationPage::new(authority, Revision::new(1), 0)
            .with_sessions(vec![
                SessionRecord::new(session, "budget", Revision::new(1))
                    .with_live(Some(SessionId::new(1)))
                    .with_arrangement(Some(arrangement())),
            ])
            .with_resources(records.clone());
        crate::wire_fixture::organization(&client, &asked, page);
        let mut doc = ArrangementDoc::default();
        doc.add_group("first".to_owned(), id(1));
        doc.add_group("second".to_owned(), id(2));
        install(&client, &records, &doc, Revision::new(1));
        let doc = client
            .organization()
            .arrangement_document(&session)
            .unwrap()
            .2;
        (client, desk, doc, records)
    }

    fn changed_eligibility(stacked: bool) {
        let (client, desk, doc, records) = fixture();
        let mut closed = Closed::capture(
            &desk.connection,
            &client,
            records[0].session,
            doc.groups[0].clone(),
            0,
            vec![id(1)],
            31.0,
        )
        .expect("qualified original tab");
        let mut fresh = doc;
        if stacked {
            fresh.slots.push(Slot {
                strip: vec![id(1), id(3)],
                default: 0,
                shown: 0,
            });
        } else {
            fresh.groups.truncate(1);
        }
        install(&client, &records, &fresh, Revision::new(2));
        crate::wire_fixture::outbound(&client);
        let before =
            client.with_control(|control| control.pending_organization_operations().count());
        client.with_control(|control| {
            assert!(
                closed
                    .hide(&desk.connection, control, desk.shown_resource())
                    .is_err()
            );
            assert_eq!(control.pending_organization_operations().count(), before);
        });
        assert!(
            crate::wire_fixture::outbound(&client).is_empty(),
            "no stale write or kill"
        );
    }

    #[test]
    fn hide_rechecks_that_the_original_group_is_not_the_last_group() {
        changed_eligibility(false);
    }

    #[test]
    fn hide_rechecks_new_slot_tabs_before_removing_the_group() {
        changed_eligibility(true);
    }
}
