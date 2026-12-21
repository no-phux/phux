//! What each runtime event does to the window.

use phux_client_runtime::Client;
use phux_client_runtime::control::{Event, Observation};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::DetachReason;
use rune::Tx;

use super::{Desk, NoticeKind};

mod receipts;
mod spawn;
#[cfg(test)]
mod tests;
pub(super) use receipts::Receipts;

/// What one observed batch did to the window.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Observed {
    /// Something the view reads changed.
    pub changed: bool,
    /// The arrangement may have moved: not output alone.
    pub rearrange: bool,
    /// The server's shape changed (a terminal, a session, the topology),
    /// not just what prints: news that moves on its springs.
    pub reshaped: bool,
}

impl Desk {
    /// What an observation says about the connection itself. The topology
    /// is only sampled when the batch can have changed it.
    pub(super) fn follow_connection(
        &mut self,
        client: &Client,
        observation: &mut Observation,
    ) -> bool {
        let mut changed = observation.status != self.connection.status;
        if observation.connection_epoch != self.connection.epoch {
            self.connection.split_picker = None;
            changed |= self.retire_pending();
            self.connection.resources.clipboard_reads.retire_terminals();
            if let Some(panel) = self.quick.as_mut() {
                panel.forget_move();
            }
            self.retire_documents(client);
            self.first_contact();
            self.connection.epoch = observation.connection_epoch;
            self.connection.focus_told = None;
            changed |= self.reopen_after_reconnect(client);
        }
        self.connection.status = observation.status;
        let failure = observation.last_error.take();
        if let Some(error) = failure.filter(|_| self.connection.status.is_terminal()) {
            changed |= self.connection.error.as_ref() != Some(&error);
            self.failed_with(&error);
            self.connection.error = Some(error);
        }
        if let Some(topology) = observation.topology.take()
            && self.connection.topology.as_ref() != Some(&topology)
        {
            for pane in &topology.panes {
                self.activities.marked(&pane.terminal_id, pane.unseen);
            }
            self.connection.topology = Some(topology);
            self.hide_held_sessions();
            changed = true;
        }
        if self.connection.server.is_none() {
            self.connection.server = client.server().map(|info| format!("{info:?}"));
        }
        if changed || observation.events.iter().any(changes_resources) {
            changed |= self.refresh_resources(client);
        }
        changed
    }

    /// Reconcile a coalesced event batch with its latest-incarnation snapshot
    /// before exposing any resource publications to the window.
    pub(super) fn observe(
        &mut self,
        client: &Client,
        mut observation: Observation,
        tx: &mut Tx,
    ) -> Observed {
        if !self.connection.owns_client(client) {
            return Observed::default();
        }
        // Qualify this observation's handles without sampling a newer HELLO
        // for an old batch. The epoch and identity are read under one lock.
        let scope = client.with_control(|control| {
            (control.connection_epoch() == observation.connection_epoch).then(|| {
                (
                    control.server().map(|server| server.id.clone()),
                    control.attached_client_id(),
                )
            })
        });
        let Some((scope, own_client)) = scope else {
            return Observed::default();
        };
        let mut changed = self.connection.view_size.own_client != own_client;
        self.connection.view_size.own_client = own_client;
        if observation.topology.is_some()
            && observation.status == phux_client_runtime::control::Status::Attached
        {
            // A question can be raised against the still-displayed old panes
            // between observing a reconnect and receiving its first topology.
            if self.connection.view_epoch != observation.connection_epoch {
                changed |= self.retire_pending();
            }
            if self.connection.view_server.is_some() && self.connection.view_server != scope {
                self.note_returning_pane();
            }
            self.connection.view_server = scope;
            self.connection.view_epoch = observation.connection_epoch;
        }
        self.fence_epoch_events(&mut observation.events, observation.connection_epoch);
        changed |= self.follow_connection(client, &mut observation);
        changed |= self.reconcile_receipts(client, tx);
        // Output alone can't move anything: no layout pass per keystroke.
        let rearrange = changed || observation.events.iter().any(moves_layout);
        let reshaped = observation.events.iter().any(changes_resources);
        let marks = self.activities.news();
        for event in observation.events {
            changed |= self.apply(client, event, tx);
        }
        changed |= self.return_to_pane();
        // An agent's state, name or question that changed what a row shows
        // moves as an arrival does: the state's mark crossfades and its word
        // rolls in rather than popping. A busy agent's restatements and a
        // shell's commands (every typed line) move nothing.
        let reshaped = reshaped || self.activities.news() != marks;
        Observed {
            changed,
            rearrange,
            reshaped,
        }
    }

    pub(super) fn apply(&mut self, client: &Client, event: Event, tx: &mut Tx) -> bool {
        let on_screen = self.visible_panes();
        let marked = self.activities.apply(&event, &on_screen);
        let rang = self.ring_in_view(&event, &on_screen, tx);
        let inbox = self.inbox_event(client, &event);
        marked | rang | inbox | self.apply_view(client, event, tx)
    }

    /// A bell in a pane you can see lights its edge (`alerts::bell`) and
    /// wakes the window to put it out.
    fn ring_in_view(&mut self, event: &Event, on_screen: &[ResourceId], tx: &mut Tx) -> bool {
        let Event::Bell { terminal_id } = event else {
            return false;
        };
        if !on_screen.contains(terminal_id) {
            return false;
        }
        let alerts = &mut self.inbox.alerts;
        alerts.bell.ring(terminal_id, self.clock, &alerts.policy);
        tx.wake_after(std::time::Duration::from_secs_f64(
            crate::alerts::bell::FLASH_SECS,
        ));
        true
    }

    /// The terminals in front of the person.
    pub(super) fn on_screen(&self) -> Vec<ResourceId> {
        self.connection.layout.as_ref().map_or_else(
            || {
                self.connection
                    .shown
                    .iter()
                    .map(|s| s.resource.clone())
                    .collect()
            },
            phux_client_core::layout::leaves,
        )
    }

    fn apply_view(&mut self, client: &Client, event: Event, tx: &mut Tx) -> bool {
        // The forwards see every event first; it never consumes one.
        let forwarded = self.forward_event(&event);
        forwarded | self.apply_view_event(client, event, tx)
    }

    fn apply_view_event(&mut self, client: &Client, event: Event, tx: &mut Tx) -> bool {
        match event {
            // A stale wake reads nothing: a newer one follows it.
            Event::DocumentPublished {
                resource_id,
                generation,
            } => client
                .acquire_document_at(&resource_id, generation)
                .is_some_and(|publication| self.publish_document(&publication)),
            Event::TerminalChanged { terminal_id } if self.view_of(&terminal_id).is_some() => {
                self.relink(&terminal_id);
                self.generation += 1;
                true
            }
            Event::TerminalCreation {
                request_id,
                outcome,
            } => self.creation(client, request_id, outcome),
            Event::TerminalSpawned {
                request_id,
                terminal_id,
                error,
            } => self.spawned(client, request_id, terminal_id, error),
            Event::TerminalClosed {
                terminal_id,
                exit_status,
                ..
            } => {
                self.popup_ended(client, &terminal_id)
                    | self.resource_closed(client, &terminal_id, exit_status)
            }
            Event::TerminalsClosed {
                error: Some(error), ..
            } => {
                self.say(
                    NoticeKind::Error,
                    format!("Some close requests could not be confirmed. {error}"),
                );
                true
            }
            Event::OrganizationOperation { operation, outcome } => {
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                let extension = self.plugin_layout_outcome(client, operation, &outcome);
                #[cfg(not(any(target_os = "linux", target_os = "macos")))]
                let extension = false;
                extension
                    | self.session_creation_outcome(client, operation, &outcome)
                    | self.restore_outcome(operation, &outcome)
                    | self.quick_move_outcome(client, operation, &outcome)
                    | self.sidebar_move_outcome(client, operation, &outcome)
                    | self.layout_outcome(client, operation, outcome)
            }
            event @ Event::Frame(_) => phux_client_runtime::control::forward::agent_request(event)
                .is_some_and(|request| self.agent_request(request)),
            Event::ClipboardWrite { terminal_id, text } => {
                self.clipboard_write(terminal_id, text.0, tx)
            }
            Event::ClipboardRead {
                terminal_id,
                selection,
            } => self.clipboard_read(terminal_id, selection, tx),
            Event::OpenUrl {
                terminal_id,
                id,
                url,
            } => self.open_url_asked(terminal_id, id, &url),
            Event::Note {
                terminal_id,
                note: Some(note),
                live: true,
            } if !self.inbox.muted.contains_key(&terminal_id) => {
                self.note_posted(&terminal_id, &note)
            }
            Event::PortsChanged { terminal_id, .. } => self.ports_changed(&terminal_id),
            Event::NotifyMode { terminal_id, mode } => {
                if mode.alerts() {
                    self.inbox.muted.remove(&terminal_id).is_some()
                } else {
                    self.inbox.muted.insert(terminal_id, mode) != Some(mode)
                }
            }
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            Event::CommandResult {
                request_id,
                ref result,
            } if self.plugin_command_result(client, request_id, result) => true,
            Event::CommandResult {
                request_id,
                ref result,
            } if self.host_copied(request_id, result, tx) => true,
            Event::CommandResult {
                request_id,
                ref result,
            } if crate::features::command_result(self, client, request_id, result) => true,
            other => self.apply_connection(client, other),
        }
    }

    pub(super) fn terminal_has_keyboard(&self, id: &ResourceId) -> bool {
        let keyboard = self.keyboard();
        self.focused && keyboard.is_some_and(|(has, view)| has == id && view.is_some())
    }

    pub(super) fn apply_connection(&mut self, client: &Client, event: Event) -> bool {
        match event {
            Event::Exited {
                terminal_id,
                exit_status,
                ..
            } => {
                self.popup_ended(client, &terminal_id)
                    | self.producer_ended(&terminal_id, exit_status)
            }
            Event::ConnectionLost { .. } => {
                self.retire_documents(client);
                true
            }
            Event::TerminalKilled {
                terminal_id,
                error: Some(reason),
                ..
            } if terminal_id.host().is_some() => {
                self.say(
                    NoticeKind::Error,
                    format!("Couldn't close {terminal_id}: {reason}"),
                );
                true
            }
            // The server ended this attach and keeps the socket. Nothing is
            // lost: `settle_home` picks another session on this connection.
            // A new foreground renames the pane in the sidebar.
            Event::Detached {
                reason: Some(DetachReason::SessionKilled),
                ..
            }
            | Event::StatusChanged(_)
            | Event::TopologyChanged
            | Event::OrganizationChanged
            | Event::BackgroundWork { .. } => true,
            Event::Detached { reason, message } => {
                let said = reason.map(|reason| reason.describe().to_owned());
                self.link.ended = said.or_else(|| (!message.is_empty()).then_some(message));
                true
            }
            Event::ConnectionOpened { .. } => {
                self.link.ended = None;
                true
            }
            Event::OrganizationUnavailable { .. } => {
                self.link.org_unavailable = Some(self.connection.epoch);
                true
            }
            Event::InputDelivery {
                delivery_id,
                outcome,
                code,
                message,
            } => {
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                if self.plugin_paste_delivered(delivery_id, outcome) {
                    return true;
                }
                self.composer_delivered(delivery_id, outcome, code, &message)
                    || self.paste_delivered(delivery_id, outcome)
            }
            // Keys a dropped link carried that the runtime could not resend.
            Event::TypedInputLost(loss) => {
                self.say(NoticeKind::Error, loss.message);
                true
            }
            Event::Attached { .. } => {
                self.connection.in_view.clear();
                if self.connection.view_size.locked {
                    self.claim_size_lock(true);
                }
                // ATTACHED lists hub-local panes only. Fetch the host
                // inventory so saved satellite leaves can open again.
                client.with_control(|control| {
                    if control.server().is_some_and(|server| {
                        server.has(phux_protocol::caps::ServerFeature::HostSessions)
                    }) {
                        control.refresh_topology();
                    }
                });
                true
            }
            other => self.apply_document_subscription(client, other),
        }
    }

    fn apply_document_subscription(&mut self, client: &Client, event: Event) -> bool {
        match event {
            Event::TerminalAttached {
                request_id,
                terminal_id,
                error,
            } => {
                let answered = self
                    .connection
                    .view_intents
                    .get_mut(&terminal_id)
                    .is_some_and(|intent| {
                        intent.subscription_answer(request_id, error.is_some())
                            || (error.is_some() && intent.stream_refused())
                    });
                if answered && let Some(reason) = error {
                    self.abandon_unplaced_split(&terminal_id);
                    self.handle_pane_open_failure(&terminal_id, &reason);
                }
                answered
            }
            Event::CommandResult { request_id, result } => {
                self.reopen_result(request_id, &result)
                    || self.session_preview_result(request_id, &result)
                    || self.document_input_result(request_id, &result)
                    || self.document_subscription_result(client, request_id, result)
            }
            Event::TopologySnapshot { snapshot, .. } => {
                self.connection.resources.input.note_snapshot(&snapshot);
                true
            }
            Event::TerminalDetached {
                terminal_id,
                error: None,
                ..
            } => self.document_detached(&terminal_id),
            _ => false,
        }
    }

    fn resource_closed(&mut self, client: &Client, id: &ResourceId, exit: Option<i32>) -> bool {
        let producer = self.producer_ended(id, exit);
        let document = self.forget_document(client, id);
        self.connection.tabs.recent.retain(|left| left != id);
        // The next of a closing tab, asked for a moment ago.
        let pending = self.connection.shown.is_none()
            && self
                .connection
                .wanted
                .as_ref()
                .is_some_and(|(wanted, _)| wanted == id);
        if self
            .connection
            .shown
            .as_ref()
            .is_some_and(|s| &s.resource == id)
            || pending
        {
            let closed = std::slice::from_ref(id);
            let next = self.after_closing(closed);
            self.close_shown(client, closed);
            self.drop_leaf(id);
            if let Some(next) = next {
                self.want_automatic(next);
            }
            return true;
        }
        self.drop_leaf(id);
        let other = self.connection.others.remove(id);
        if let Some(view) = other.flatten() {
            let _ = client.destroy_view(view);
        }
        let cancelled = self
            .connection
            .wanted
            .take_if(|(wanted, _)| wanted == id)
            .is_some();
        producer || document || other.is_some() || cancelled
    }

    fn handle_pane_open_failure(&mut self, terminal_id: &ResourceId, reason: &str) {
        let pane = self
            .connection
            .topology
            .as_ref()
            .and_then(|topology| topology.pane(terminal_id));
        let text = pane.map_or_else(
            || format!("Couldn't open a pane: {reason}"),
            |pane| {
                format!(
                    "Couldn't open {}: {reason}",
                    crate::palette::pane_label(pane)
                )
            },
        );
        let session_id = pane.map(|pane| pane.session_id);
        self.say(NoticeKind::Error, text);
        let wanted = self
            .connection
            .wanted
            .as_ref()
            .is_some_and(|(wanted, _)| wanted == terminal_id);
        if wanted
            && let Some(session_id) = session_id
            && self.shown_session() != Some(session_id)
            && let Some(fallback) = self.fallback_session_pane(session_id, terminal_id)
        {
            self.want_automatic(fallback);
        }
    }

    fn fallback_session_pane(&self, session_id: u32, failed: &ResourceId) -> Option<ResourceId> {
        let topology = self.connection.topology.as_ref()?;
        super::sessions::default_pane(topology, session_id, |id| {
            id == failed || self.recently_closed(id) || self.current_view_refused(id)
        })
    }
}

pub(super) const fn moves_layout(event: &Event) -> bool {
    !matches!(
        event,
        Event::TerminalChanged { .. } | Event::DocumentPublished { .. }
    )
}

pub(super) const fn changes_resources(event: &Event) -> bool {
    matches!(
        event,
        Event::OrganizationChanged
            | Event::TopologyChanged
            | Event::Attached { .. }
            | Event::ConnectionOpened { .. }
    )
}
