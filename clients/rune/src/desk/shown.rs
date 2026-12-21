//! Which terminal is on screen: asking for one, opening its view, and
//! carrying that across a reconnect.

use std::time::Instant;

use phux_client_runtime::control::Status;
use phux_client_runtime::{Client, ViewId};
use phux_protocol::ids::{ResourceId, ResourceKey};

use super::{Desk, NoticeKind, Shown, WANTED_GRACE, input, sessions};

pub(super) mod opening;
#[cfg(feature = "opencode-view")]
mod retire;
pub(super) mod switch;

// View leases end with their window, including an embedded native host.
impl Drop for Desk {
    fn drop(&mut self) {
        crate::features::shutdown(self);
        self.release_connection_views();
    }
}

impl Desk {
    /// The live runtime client's `HELLO` server incarnation id, if any.
    pub(crate) fn live_server_identity(&self) -> Option<Vec<u8>> {
        self.connection
            .client
            .as_ref()
            .and_then(|client| client.server().map(|info| info.id))
    }

    /// Attachments keep their origin across a reconnect, even before `HELLO`.
    pub(crate) fn server_identity(&self) -> Option<Vec<u8>> {
        self.live_server_identity()
            .or_else(|| self.connection.view_server.clone())
    }

    /// Shared by window destruction and explicit runtime replacement. Keeping
    /// external client clones alive must not keep this window's leases alive.
    pub(super) fn release_connection_views(&mut self) {
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        // Window teardown retires presentation, never durable execution.
        self.close_popup(&client, false);
        if let Some(view) = self.connection.shown.take().and_then(|s| s.view) {
            let _ = client.destroy_view(view);
        }
        for view in self.connection.others.drain().filter_map(|(_, v)| v) {
            let _ = client.destroy_view(view);
        }
    }
    pub(super) fn want(&mut self, terminal: ResourceId) {
        if !self.intend(&terminal) {
            return;
        }
        // A choice of the person's own replaces the pane a restart left.
        self.connection.resources.returning_pane = None;
        self.connection.view_choice += 1;
        self.connection
            .opening
            .panes
            .remove(&Some(terminal.clone()));
        self.request_terminal(terminal);
    }

    fn request_terminal(&mut self, terminal: ResourceId) {
        self.retry_document(&terminal);
        self.connection.resources.returning = None;
        if let Some(document) = self.connection.resources.entries.get(&terminal) {
            self.connection
                .resources
                .dismissed
                .remove(&document.record.key);
        }
        self.hint_phone_attach_size(&terminal);
        self.connection.wanted = Some((terminal, Instant::now()));
    }

    /// The persistent key of the pane on screen, from the topology it was
    /// listed in.
    pub(super) fn shown_pane_key(&self) -> Option<ResourceKey> {
        let shown = self.connection.shown.as_ref()?;
        self.connection
            .topology
            .as_ref()?
            .pane(&shown.resource)?
            .key
    }

    /// The server is about to be another incarnation: remember the pane on
    /// screen by key, since its id may now name another terminal.
    pub(super) fn note_returning_pane(&mut self) {
        let key = self.shown_pane_key();
        let pane = &mut self.connection.resources.returning_pane;
        *pane = key.or(*pane);
    }

    /// Show the remembered pane once the new incarnation lists its key.
    pub(super) fn return_to_pane(&mut self) -> bool {
        let Some(key) = self.connection.resources.returning_pane else {
            return false;
        };
        let Some(id) = self.connection.topology.as_ref().and_then(|topology| {
            topology
                .panes
                .iter()
                .find(|pane| pane.key == Some(key))
                .map(|pane| pane.terminal_id.clone())
        }) else {
            return false;
        };
        self.connection.resources.returning_pane = None;
        if self
            .connection
            .shown
            .as_ref()
            .is_some_and(|s| s.resource == id)
        {
            return false;
        }
        self.want_automatic(id);
        true
    }

    /// Recovery can show a fallback without replacing the person's last choice.
    pub(super) fn want_automatic(&mut self, terminal: ResourceId) {
        let returning = self.connection.resources.returning;
        if !self.connection.view_intents.contains_key(&terminal) && !self.intend(&terminal) {
            return;
        }
        self.request_terminal(terminal);
        self.connection.resources.returning = returning;
    }

    /// A fresh view intent for `terminal` on the current client; false
    /// without one.
    fn intend(&mut self, terminal: &ResourceId) -> bool {
        let Some(client) = self.connection.client.as_ref() else {
            return false;
        };
        let intent = super::view_intent::ViewIntent::new(
            client,
            terminal,
            self.connection.view_server.clone(),
            self.connection.view_epoch,
        );
        self.connection
            .view_intents
            .insert(terminal.clone(), intent);
        true
    }

    pub(super) fn drop_shown(&mut self, client: &Client) -> Option<ResourceId> {
        if let Some(phone) = self.phone.as_mut() {
            phone.reset_navigation();
        }
        let shown = self.connection.shown.take()?;
        if let Some(view) = shown.view {
            let _ = client.destroy_view(view);
        }
        self.connection.fitted.remove(&shown.resource);
        self.connection.painted.replace(None);
        Some(shown.resource)
    }

    pub(super) fn close_shown(&mut self, client: &Client, excluded: &[ResourceId]) {
        let next = self.phone_close_target(client, excluded);
        self.drop_shown(client);
        // Fall back to whatever the server now focuses.
        self.connection.wanted = None;
        if let Some(next) = next {
            self.want_automatic(next);
        }
    }

    /// Mirrors and topology may still describe the beginning of a coalesced
    /// batch. Choose from the retained phone group, but validate against the
    /// latest organization and terminal roster, excluding the whole hide batch.
    fn phone_close_target(&self, client: &Client, excluded: &[ResourceId]) -> Option<ResourceId> {
        let tree = self.phone.as_ref()?.tree.as_ref()?;
        let shown = self
            .connection
            .shown
            .as_ref()
            .map(|shown| &shown.resource)
            .or_else(|| self.connection.wanted.as_ref().map(|(id, _)| id))?;
        let all = phux_client_core::layout::leaves(tree);
        let at = all.iter().position(|id| id == shown)?;
        let org = client.organization();
        if !org.is_live() {
            return None;
        }
        let topology = client.topology();
        all[..at]
            .iter()
            .rev()
            .chain(all[at + 1..].iter())
            .filter(|id| !excluded.contains(id))
            .find(|id| {
                let Some(record) = org.resource_by_live(id) else {
                    return false;
                };
                if self.connection.resources.dismissed.contains(&record.key) {
                    return false;
                }
                if record.kind.is_terminal() {
                    return topology.as_ref().is_some_and(|t| t.pane(id).is_some());
                }
                record.kind.is_document() && !self.connection.resources.execution_closed(record)
            })
            .cloned()
    }

    /// A transport epoch is not a publication replacement. Retained offline
    /// views stay valid; dead views retry only their original source below.
    /// A gesture in flight was aimed at the previous connection's screen and
    /// never lands on this one. True when that dropped one.
    pub(super) fn reopen_after_reconnect(&mut self, _client: &Client) -> bool {
        self.connection.fetched.clear();
        self.connection.fitted.clear();
        let moving = self
            .phone
            .as_mut()
            .is_some_and(super::phone::Phone::forget_gesture);
        let native_menu =
            (self.native.as_ref().filter(|_| self.native_chrome())).is_some_and(|native| {
                native.held_menu.is_some()
                    || self
                        .phone
                        .as_ref()
                        .is_some_and(|phone| phone.menu.is_some())
            });
        // Retire the touch, not just its preview. This also releases any
        // selection or program mouse capture through the existing cleanup.
        self.phone_interrupted();
        moving || native_menu
    }

    /// Let go of views the engine forgot. A terminal whose replica leaves
    /// and comes back (a resync, a detach) loses every view on it, and a
    /// dead view paints "Opening…" forever. The shown one is asked for again
    /// and the layout reopens the rest, as soon as the replica is back.
    pub(super) fn drop_dead_views(&mut self, client: &Client) -> bool {
        let dead = |view| client.view_generation(view).is_none();
        let before = self.connection.others.len();
        self.connection
            .others
            .retain(|_, view| view.is_none_or(|view| !dead(view)));
        let pruned = self.connection.others.len() != before;
        let dropped = if self
            .connection
            .shown
            .as_ref()
            .and_then(|s| s.view)
            .is_some_and(dead)
            && let Some(terminal) = self.drop_shown(client)
        {
            if self.connection.wanted.is_none() {
                self.want_automatic(terminal);
            }
            true
        } else {
            false
        };
        pruned || dropped
    }

    /// Which terminal should be on screen, if it is not yet: the one the user
    /// asked for, a new session's once it is selected, else the server's
    /// focus. `None` also while waiting on one of those.
    pub(super) fn target(&mut self, client: &Client) -> Option<ResourceId> {
        self.connection.topology.as_ref()?;
        if self.connection.shown.is_none() && self.phone_session_ended() {
            return None;
        }
        if let Some(target) = self.wanted_target() {
            return Some(target);
        }
        if self.connection.pending_session.is_some() {
            return self.new_session_target(client);
        }
        if self.connection.shown.is_some() {
            return None;
        }
        let topology = self.connection.topology.as_ref()?;
        let selected = client.selected_session()?;
        let pane = self
            .default_session_pane(topology, selected)
            .or_else(|| self.default_document(selected))?;
        // Chosen from this server's own inventory. A restarted server may
        // number its restored terminals as before; a request for that id
        // left from before the restart can never be met and would refuse
        // this choice until Try again.
        let server = self.connection.view_server.as_deref();
        let intents = &mut self.connection.view_intents;
        if intents.get(&pane).is_some_and(|i| !i.of_server(server)) {
            intents.remove(&pane);
        }
        Some(pane)
    }

    fn default_session_pane(
        &self,
        topology: &phux_client_runtime::control::Topology,
        session_id: u32,
    ) -> Option<ResourceId> {
        sessions::default_pane(topology, session_id, |id| {
            self.recently_closed(id) || self.current_view_refused(id)
        })
        .or_else(|| sessions::default_pane(topology, session_id, |id| self.recently_closed(id)))
    }

    fn wanted_target(&mut self) -> Option<ResourceId> {
        if let Some((terminal, since)) = &self.connection.wanted {
            let listed = self.lists_resource(terminal);
            if listed || since.elapsed() < WANTED_GRACE {
                return Some(terminal.clone());
            }
            // Gone (a restarted server, a closed pane): fall back below.
            self.connection.wanted = None;
        }
        None
    }

    fn new_session_target(&mut self, client: &Client) -> Option<ResourceId> {
        // The receipt, rather than the old socket's selection fence, decides
        // whether a journaled create can still supply a session key.
        if self.link.creating.is_some() {
            return None;
        }
        if !self
            .connection
            .pending_session_origin
            .as_ref()
            .is_some_and(|origin| origin.is_current(&self.connection))
        {
            self.connection.pending_session = None;
            self.connection.pending_session_origin = None;
            self.link.created = None;
            self.link.created_target = None;
            return None;
        }
        let topology = self.connection.topology.as_ref()?;
        let name = self.connection.pending_session.as_ref()?;
        let session = self.link.created.map_or_else(
            || {
                topology
                    .sessions
                    .iter()
                    .find(|session| &session.name == name)
            },
            |key| {
                topology
                    .sessions
                    .iter()
                    .find(|session| session.key == Some(key))
            },
        )?;
        if client.selected_session() != Some(session.id) {
            return None;
        }
        let target = self
            .default_session_pane(topology, session.id)
            .or_else(|| self.default_document(session.id));
        self.connection.pending_session = None;
        self.connection.pending_session_origin = None;
        self.link.created = None;
        self.link.created_target = None;
        if target.is_none() {
            // An existing persistent session can be empty. Completing its
            // attach must stop showing the previous session's terminal.
            self.drop_shown(client);
        }
        target
    }

    /// Retry the original presentation intent, never a newer incarnation of
    /// the same numeric handle. Only a missing first publication may attach.
    pub(super) fn create_view(&mut self, client: &Client, terminal: &ResourceId) -> Option<ViewId> {
        if !self.connection.owns_client(client) {
            return None;
        }
        let (server, epoch) = (
            self.connection.view_server.clone(),
            self.connection.view_epoch,
        );
        let intent = (self.connection.view_intents)
            .entry(terminal.clone())
            .or_insert_with(|| {
                super::view_intent::ViewIntent::new(client, terminal, server, epoch)
            });
        if let Some(view) = intent.open(client, terminal, epoch) {
            return Some(view);
        }
        if intent.refused() {
            return None;
        }
        let here = (self.connection.topology.as_ref())
            .and_then(|topology| topology.pane(terminal))
            .is_some_and(|pane| {
                terminal.host().is_some() || client.selected_session() == Some(pane.session_id)
            });
        if here && client.status() == Status::Attached {
            intent.subscribe(client, terminal);
        }
        None
    }

    /// What a terminal opening makes old news. A failure stays its full time:
    /// a warning raised by the reconnect that reopened this view is exactly
    /// what the person is about to need.
    fn clear_passing_notice(&mut self) {
        self.dismiss_notices(|n| n.kind == NoticeKind::Info || n.text == input::INPUT_PAUSED);
    }

    /// Keep the exact target until its first publication. A refused source
    /// ends that choice; only an explicit selection can qualify a new one.
    fn await_terminal(&mut self, client: &Client, target: &ResourceId) {
        if self
            .connection
            .view_intents
            .get(target)
            .is_some_and(super::view_intent::ViewIntent::refused)
        {
            self.connection.wanted = None;
            return;
        }
        if self.connection.wanted.is_none() {
            self.want_automatic(target.clone());
        }
        self.select_wanted_session(client, target);
    }

    /// Adopt only this window's qualified intent, never a session-name guess.
    fn select_wanted_session(&self, client: &Client, target: &ResourceId) {
        if self.connection.owns_client(client)
            && let Some(intent) = self.connection.view_intents.get(target)
        {
            intent.select_terminal_session(client, target);
        }
    }

    /// Open the target once its replica is ready.
    pub(super) fn open_wanted(&mut self, client: &Client) -> bool {
        self.phone_note_session();
        let Some(target) = self.target(client) else {
            return false;
        };
        self.subscribe_document(client, &target);
        if self
            .connection
            .shown
            .as_ref()
            .is_some_and(|s| s.resource == target)
        {
            self.select_wanted_session(client, &target);
            self.connection.wanted = None;
            return false;
        }
        if self.connection.others.contains_key(&target) {
            self.select_wanted_session(client, &target);
            let returning = self.connection.resources.returning;
            self.focus_pane(&target);
            self.connection.resources.returning = returning;
            self.connection.wanted = None;
            self.note_shown();
            self.tend_held();
            return true;
        }
        let view = if self.is_document(&target) {
            None
        } else {
            let Some(view) = self.create_view(client, &target) else {
                self.await_terminal(client, &target);
                return false;
            };
            Some(view)
        };
        self.select_wanted_session(client, &target);
        // The old focus stays on screen if the layout still shows it.
        let left_viewless = if let Some(old) = self.connection.shown.take() {
            let viewless = old.view.is_none();
            if viewless
                && self.connection.layout.as_ref()
                    == Some(&phux_client_core::layout::LayoutNode::Leaf(
                        old.resource.clone(),
                    ))
            {
                self.connection.layout =
                    Some(phux_client_core::layout::LayoutNode::Leaf(target.clone()));
            }
            self.remember_leaving(&old, &target);
            self.leaving(&old.resource, &target);
            self.connection.others.insert(old.resource, old.view);
            self.connection.painted.replace(None);
            viewless
        } else {
            false
        };
        self.see_pane(&target);
        self.connection.shown = Some(Shown {
            resource: target,
            view,
        });
        if let Some(phone) = self.phone.as_mut() {
            phone.reset_navigation();
            if let Some(shown) = self.connection.shown.as_ref() {
                let leaf = phux_client_core::layout::LayoutNode::Leaf(shown.resource.clone());
                self.connection.layout = Some(leaf);
            }
        }
        self.connection.wanted = None;
        self.settle_created_shown(client);
        self.note_shown();
        // What was typed on the way here lands in the frame it does.
        self.tend_held();
        self.clear_passing_notice();
        self.say_link_moved();
        if left_viewless {
            crate::features::before_poll(self);
        }
        self.generation += 1;
        true
    }
}

#[cfg(test)]
mod reconnect;

#[cfg(test)]
mod unstreamed;

#[cfg(test)]
mod resubscribed;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod source_admission;

#[cfg(test)]
mod session_context;

#[cfg(test)]
mod session_ended;
