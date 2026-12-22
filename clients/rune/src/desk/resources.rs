//! Live document mirrors. Organization keys are identity; handles are only
//! addresses on the current connection. No terminal view is ever allocated.

use crate::num;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use phux_client_core::session::DocumentPublication;
use phux_client_runtime::Client;
use phux_protocol::ids::{ResourceId, ResourceKey};
use phux_protocol::wire::frame::ResourceRecord;

use super::Desk;

mod input;
mod satellite;
mod screens;
mod selection;
mod startup;
mod subscriptions;
mod surface;
mod typed;
pub(crate) use startup::Source;
use subscriptions::Subscription;

#[cfg(test)]
mod tests;

#[derive(Default)]
pub struct Resources {
    pub entries: HashMap<ResourceId, Document>,
    pub images: Option<rune::ImageCache>,
    decodes: surface::Decodes,
    pub(super) dismissed: HashSet<ResourceKey>,
    pub(super) returning: Option<ResourceKey>,
    /// The pane on screen when the server came back as a new incarnation
    /// (an in-place upgrade): its ids are new, its key is not (phux-ed8lq).
    pub(super) returning_pane: Option<ResourceKey>,
    pub(super) starting: HashMap<u32, Source>,
    pub(super) producers: HashMap<ResourceId, Source>,
    server: Option<Vec<u8>>,
    pending: HashMap<ResourceId, PendingDocument>,
    // RESOURCE_CLOSED can precede the organization journal. Fence that
    // execution until inventory removes or replaces it, never the stable key.
    closed: HashMap<ResourceId, ResourceRecord>,
    /// Which documents take pane input, and the sends awaiting a reply.
    pub(super) input: phux_client_core::document_input::DocumentInputs,
    /// The copy from a host clipboard awaiting its reply.
    pub(super) copying: Option<u32>,
    /// The paste in flight to a host, whose failure is worth a notice.
    pub(super) pasting: Option<u32>,
    /// The screen and window picker.
    pub screens: screens::Screens,
    /// Admission survives connection replacement, including retired jobs.
    viewers: crate::document_viewer::Pool,
    /// OSC 52 reads: this window's grants and recent questions.
    pub(super) clipboard_reads: super::clipboard_read::ClipboardReads,
    /// OSC 52 writes: this window's policy and held question.
    pub(super) clipboard_writes: super::clipboard_write::ClipboardWrites,
    /// When a pane's link was last declined.
    pub(super) link_declined: Option<std::time::Instant>,
    /// `Desk::addressable` as last built, and what from.
    pub(crate) addressable: crate::addressable::Memo,
    pub(super) lifetimes: super::exited::Lifetimes,
}

impl std::fmt::Debug for Resources {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Resources").finish_non_exhaustive()
    }
}

#[derive(Debug)]
struct PendingDocument {
    publication: Arc<DocumentPublication>,
    since: Instant,
}

#[derive(Debug)]
pub struct Document {
    pub record: ResourceRecord,
    pub seq: Option<u64>,
    pub body: Body,
    /// A typed document's content type, and what is shown of it.
    pub detail: Option<String>,
    pub viewer: Option<crate::document_viewer::Presentation>,
    surface: surface::Surface,
    subscription: Subscription,
}
#[derive(Debug)]

pub enum Body {
    Pending,
    Decoding,
    Empty,
    Invalid(String),
    /// Source text: accessibility JSON or a typed text document.
    Tree(String),
    Surface(rune::Image),
}

impl Resources {
    pub(super) fn execution_closed(&self, record: &ResourceRecord) -> bool {
        record
            .live
            .as_ref()
            .and_then(|id| self.closed.get(id))
            .is_some_and(|closed| same_execution(closed, record))
    }
}

pub(crate) fn text_key(id: &ResourceId) -> String {
    format!("document-json-{id}")
}

impl Document {
    fn new(record: ResourceRecord) -> Self {
        Self {
            record,
            seq: None,
            body: Body::Pending,
            detail: None,
            viewer: None,
            surface: surface::Surface::default(),
            subscription: Subscription::Unrequested,
        }
    }

    fn publish(
        &mut self,
        publication: &DocumentPublication,
        images: Option<&rune::ImageCache>,
        decodes: &mut surface::Decodes,
    ) -> bool {
        if publication.kind != self.record.kind
            || self.seq.is_some_and(|seq| seq >= publication.seq)
        {
            return false;
        }
        self.publish_content(publication, images, decodes);
        self.seq = Some(publication.seq);
        true
    }
}

fn same_execution(a: &ResourceRecord, b: &ResourceRecord) -> bool {
    a.key == b.key
        && a.kind == b.kind
        && a.live == b.live
        && a.activation.map(|a| (a.id, a.instance)) == b.activation.map(|a| (a.id, a.instance))
}

impl Desk {
    pub fn toggle_document_source(&mut self, id: &ResourceId) {
        if let Some(viewer) = self
            .connection
            .resources
            .entries
            .get_mut(id)
            .and_then(|d| d.viewer.as_mut())
        {
            viewer.toggle();
            self.generation += 1;
        }
    }

    pub(super) fn finish_document_viewers(&mut self, tx: &mut rune::Tx) -> bool {
        if !self
            .connection
            .resources
            .entries
            .values()
            .any(|d| d.viewer.is_some())
        {
            return false;
        }
        let executable = std::env::current_exe().unwrap_or_default();
        let adapter = crate::document_viewer::Viewer::configured(
            self.file.markdown_viewer.as_deref(),
            &executable,
        );
        let widths: HashMap<_, _> = self
            .connection
            .resources
            .entries
            .keys()
            .filter_map(|id| {
                let [width, _] = self.pane_area(id)?;
                (width > 0.0).then(|| {
                    (
                        id.clone(),
                        num::sat_u16((width / 7.5).floor().clamp(10.0, 100.0)),
                    )
                })
            })
            .collect();
        let resources = &mut self.connection.resources;
        let mut changed = false;
        let mut pending = false;
        for (id, document) in &mut resources.entries {
            let (Some(viewer), Body::Tree(source), Some(width)) =
                (&mut document.viewer, &document.body, widths.get(id))
            else {
                continue;
            };
            let (updated, waiting) = viewer.poll(&mut resources.viewers, &adapter, source, *width);
            changed |= updated;
            pending |= waiting;
        }
        if pending {
            tx.wake_after(std::time::Duration::from_millis(25));
        }
        if changed {
            self.generation += 1;
        }
        changed
    }

    pub(super) fn finish_document_images(&mut self) -> bool {
        self.connection.resources.decodes.reap();
        let mut changed = false;
        // A document waiting for admission gets first use of freed slots;
        // continuously publishing surfaces cannot monopolize all decoders.
        for document in self
            .connection
            .resources
            .entries
            .values_mut()
            .filter(|d| d.surface.flight.is_none())
        {
            changed |= document.finish_surface(
                self.connection.resources.images.as_ref(),
                &mut self.connection.resources.decodes,
            );
        }
        for document in self
            .connection
            .resources
            .entries
            .values_mut()
            .filter(|d| d.surface.flight.is_some())
        {
            changed |= document.finish_surface(
                self.connection.resources.images.as_ref(),
                &mut self.connection.resources.decodes,
            );
        }
        if changed {
            self.generation += 1;
        }
        changed
    }
    /// Whether `id` is drawn without a terminal view: a document mirror, or
    /// an agent session a feature draws (`features::draws`).
    /// Nothing typed, pasted or dropped reaches either as terminal input.
    pub fn is_document(&self, id: &ResourceId) -> bool {
        self.connection.resources.entries.contains_key(id)
            || crate::features::draws(self, id).is_some()
    }

    pub(super) fn listed_resources(&self) -> Vec<ResourceId> {
        self.connection
            .topology
            .iter()
            .flat_map(|t| t.panes.iter().map(|p| p.terminal_id.clone()))
            .chain(self.connection.resources.entries.keys().cloned())
            .collect()
    }

    pub(super) fn lists_resource(&self, id: &ResourceId) -> bool {
        self.is_document(id) || self.lists(id)
    }

    pub(super) fn default_document(&self, session: u32) -> Option<ResourceId> {
        if self.connection.status != phux_client_runtime::control::Status::Attached {
            return None;
        }
        let client = self.connection.client.as_ref()?;
        let org = client.organization();
        if !org.is_live() {
            return None;
        }
        let key = org.session_by_live(phux_protocol::SessionId(session))?.key;
        let listed: Vec<_> = org
            .members(&key)
            .filter(|r| {
                r.kind.is_document() && !self.connection.resources.dismissed.contains(&r.key)
            })
            .filter(|r| !self.connection.resources.execution_closed(r))
            .filter_map(|r| r.live.clone())
            .collect();
        org.arrangement_document(&key)
            .and_then(|(_, _, doc, _)| {
                doc.active_group()
                    .and_then(|g| g.tree.as_ref())
                    .map(phux_client_core::layout::leaves)
            })
            .unwrap_or_default()
            .into_iter()
            .find(|id| listed.contains(id))
            .or_else(|| listed.first().cloned())
    }

    pub(super) fn publish_document(&mut self, publication: &Arc<DocumentPublication>) -> bool {
        let Some(document) = self
            .connection
            .resources
            .entries
            .get_mut(&publication.resource_id)
        else {
            // Bootstrap may beat the paged organization seed. Retain only
            // the newest cut until its identity arrives on this epoch.
            let pending = self
                .connection
                .resources
                .pending
                .entry(publication.resource_id.clone());
            let newer = pending.or_insert_with(|| PendingDocument {
                publication: Arc::clone(publication),
                since: Instant::now(),
            });
            if newer.publication.seq < publication.seq {
                *newer = PendingDocument {
                    publication: Arc::clone(publication),
                    since: Instant::now(),
                };
            }
            return false;
        };
        let changed = document.publish(
            publication,
            self.connection.resources.images.as_ref(),
            &mut self.connection.resources.decodes,
        );
        if changed {
            self.generation += 1;
        }
        changed
    }

    pub(super) fn retire_documents(&mut self, client: &Client) {
        let key = self
            .connection
            .shown
            .as_ref()
            .and_then(|s| self.connection.resources.entries.get(&s.resource))
            .map(|d| d.record.key);
        if key.is_some() {
            self.connection.resources.returning = self.connection.resources.returning.or(key);
            self.drop_shown(client);
            self.connection.wanted = None;
        }
        self.connection.resources.entries.clear();
        self.connection.resources.pending.clear();
        self.connection.resources.closed.clear();
        self.connection.resources.input.clear();
        // starting holds command correlations, not live resource handles;
        // reconnect receipts must settle them (including producer failures).
        self.connection.resources.producers.clear();
    }

    pub(super) fn refresh_resources(&mut self, client: &Client) -> bool {
        self.follow_document_server(client);
        // The replica can still report Live between transport loss and the
        // next HELLO/seed. Its old handles are not current-epoch identity.
        if self.connection.status != phux_client_runtime::control::Status::Attached {
            return false;
        }
        let org = client.organization();
        if !org.is_live() {
            return false;
        }
        let satellites = self.connection.topology.iter().flat_map(|t| &t.documents);
        let live: Vec<_> = org
            .resources()
            .iter()
            .filter(|r| r.kind.is_document() && r.live.is_some())
            .cloned()
            .chain(satellites.filter_map(satellite::record))
            .collect();
        self.connection
            .resources
            .closed
            .retain(|_, closed| live.iter().any(|record| same_execution(record, closed)));
        let live: Vec<_> = live
            .into_iter()
            .filter(|record| !self.connection.resources.execution_closed(record))
            .collect();
        self.retire_replaced_document(client, &live);
        let before = self.connection.resources.entries.len();
        self.connection
            .resources
            .entries
            .retain(|_, doc| live.iter().any(|r| same_execution(r, &doc.record)));
        let mut changed = self.connection.resources.entries.len() != before;
        for record in live {
            let Some(id) = record.live.clone() else {
                continue;
            };
            match self.connection.resources.entries.entry(id) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(Document::new(record));
                    changed = true;
                }
                std::collections::hash_map::Entry::Occupied(mut entry) => {
                    entry.get_mut().record = record;
                }
            }
        }
        drop(org);
        changed | self.adopt_pending_documents() | self.restore_document(client)
    }

    fn follow_document_server(&mut self, client: &Client) {
        let server = client.server().map(|s| s.id);
        // None → HELLO identity establishes this epoch; it must not retire a
        // bootstrap cut received before the first session AttachReady.
        if self.connection.resources.server.is_some() && self.connection.resources.server != server
        {
            self.retire_documents(client);
        }
        self.connection.resources.server = server;
    }

    fn adopt_pending_documents(&mut self) -> bool {
        let mut changed = false;
        for pending in std::mem::take(&mut self.connection.resources.pending).into_values() {
            let publication = &pending.publication;
            if self
                .connection
                .resources
                .entries
                .contains_key(&publication.resource_id)
            {
                changed |= self.publish_document(publication);
            } else if pending.since.elapsed() < super::WANTED_GRACE {
                self.connection
                    .resources
                    .pending
                    .insert(publication.resource_id.clone(), pending);
            }
        }
        changed
    }

    pub(super) fn forget_document(&mut self, client: &Client, id: &ResourceId) -> bool {
        self.connection.resources.pending.remove(id);
        let record = self
            .connection
            .resources
            .entries
            .remove(id)
            .map(|d| d.record)
            .or_else(|| {
                client
                    .organization()
                    .resource_by_live(id)
                    .filter(|record| record.kind.is_document())
                    .cloned()
            });
        let Some(record) = record else { return false };
        if self.connection.resources.execution_closed(&record) {
            return false;
        }
        self.connection.resources.closed.insert(id.clone(), record);
        self.mirror_unavailable();
        true
    }

    fn mirror_unavailable(&mut self) {
        self.say(super::NoticeKind::Error, "Mirror unavailable: its resource was removed or the producer ended. Open another mirror from the palette, or start a new producer.");
    }

    fn retire_replaced_document(&mut self, client: &Client, live: &[ResourceRecord]) {
        let Some(shown) = &self.connection.shown else {
            return;
        };
        let Some(old) = self.connection.resources.entries.get(&shown.resource) else {
            return;
        };
        if live.iter().any(|r| same_execution(r, &old.record)) {
            return;
        }
        let key = old.record.key;
        let returning = self.connection.resources.returning.unwrap_or(key);
        self.close_shown(client, &[]);
        // A temporary phone fallback is not an explicit focus change: the
        // replacement execution of this key still takes priority.
        self.connection.resources.returning = Some(returning);
        if !live.iter().any(|record| record.key == key) {
            self.mirror_unavailable();
        }
    }

    fn restore_document(&mut self, client: &Client) -> bool {
        if let Some(key) = self.connection.resources.returning
            && let Some(id) = self
                .connection
                .resources
                .entries
                .iter()
                .find(|(_, d)| d.record.key == key)
                .map(|(id, _)| id.clone())
        {
            self.want(id);
            return true;
        }
        let gone = self
            .connection
            .shown
            .as_ref()
            .filter(|s| s.view.is_none())
            .map(|s| s.resource.clone())
            .filter(|id| !self.is_document(id));
        let Some(gone) = gone else { return false };
        let next = self.after_closing(&[gone]);
        self.close_shown(client, &[]);
        if let Some(next) = next {
            self.want_automatic(next);
        }
        true
    }

    /// Closing a mirror removes its view from the shared arrangement. It
    /// does not close a terminal, stop its producer, or migrate its process.
    pub(super) fn hide_documents(&mut self, ids: &[ResourceId]) {
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        self.connection
            .resources
            .dismissed
            .extend(ids.iter().filter_map(|id| {
                self.connection
                    .resources
                    .entries
                    .get(id)
                    .map(|d| d.record.key)
            }));
        if let Some((session, mut doc)) = self.arrangement(&client) {
            remove_document_leaves(&mut doc, ids);
            self.write_arrangement(&client, session, &doc, "Mirror view not closed");
        }
        if self
            .connection
            .shown
            .as_ref()
            .is_some_and(|s| ids.contains(&s.resource))
        {
            let next = self.after_closing(ids);
            self.close_shown(&client, ids);
            if let Some(next) = next {
                self.want_automatic(next);
            }
        }
        self.refresh_layout(&client);
    }
}

fn remove_document_leaves(doc: &mut phux_client_core::layout::ArrangementDoc, ids: &[ResourceId]) {
    for group in &mut doc.groups {
        for id in ids {
            if let Some(tree) = &group.state.tree
                && phux_client_core::layout::leaves(tree).contains(id)
            {
                group.state.tree = phux_client_core::layout::kill_pane(tree, id).ok().flatten();
            }
        }
    }
    doc.prune_empty_groups();
}
