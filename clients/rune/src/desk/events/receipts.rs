//! Correlated replies outlive a socket; resource handles do not. Keep old
//! outcomes separate until HELLO and attach establish their destination.

use phux_client_runtime::{
    Client,
    control::{Event, Status},
};
use rune::Tx;

use super::super::ending::Endings;
use super::super::{Desk, NoticeKind};

#[derive(Default, Debug)]
pub(in crate::desk) struct Receipts {
    server: Option<Vec<u8>>,
    waiting: bool,
    deferred: Vec<(Option<Vec<u8>>, Event)>,
    /// Session closes the server has yet to answer.
    pub(in crate::desk) endings: Endings,
}

impl Receipts {
    #[cfg(test)]
    pub(in crate::desk) fn seed_server(&mut self, server: Vec<u8>) {
        self.server = Some(server);
    }

    pub(in crate::desk) const fn waiting(&self) -> bool {
        self.waiting
    }
}

impl Desk {
    pub(super) fn fence_epoch_events(&mut self, events: &mut Vec<Event>, epoch: u64) {
        let mut server = self
            .connection
            .receipts
            .server
            .clone()
            .filter(|_| !self.connection.receipts.waiting);
        self.connection.receipts.waiting |= epoch != self.connection.epoch;
        let Some(start) = events.iter().rposition(|event| {
            matches!(event,
            Event::ConnectionOpened { connection_epoch } if *connection_epoch == epoch)
        }) else {
            return;
        };
        let mut deliveries = Vec::new();
        for event in events.drain(..start) {
            match event {
                Event::InputDelivery { .. } | Event::TerminalsClosed { error: Some(_), .. } => {
                    deliveries.push(event);
                }
                Event::TerminalSpawned { .. } | Event::OrganizationOperation { .. } => {
                    self.connection
                        .receipts
                        .deferred
                        .push((server.clone(), event));
                }
                // No observation established the identity of an intermediate
                // socket. Its successes cannot prove a current handle.
                Event::ConnectionOpened { .. } => server = None,
                _ => {}
            }
        }
        events.splice(0..0, deliveries);
    }

    pub(super) fn reconcile_receipts(&mut self, client: &Client, tx: &mut Tx) -> bool {
        let mut changed = self.settle_failed_receipts(client, tx);
        if self.connection.status.is_terminal() {
            self.connection.receipts.waiting = false;
            self.connection.receipts.deferred.clear();
            return changed | self.retire_session_creation() | self.cancel_old_placements(client);
        }
        // server() still reports the old HELLO while Connecting. Attach is
        // the barrier for both the new identity and its organization replica.
        if self.connection.status != Status::Attached {
            return changed;
        }
        let Some(server) = self.connection.view_server.clone() else {
            return changed;
        };
        changed |= self.retire_stale_popup(client);
        if self.connection.receipts.waiting
            && self
                .connection
                .receipts
                .server
                .as_ref()
                .is_some_and(|old| *old != server)
        {
            changed |= self.retire_session_creation();
            changed |= self.cancel_old_placements(client);
            self.connection.receipts.deferred.clear();
        }
        self.connection.receipts.server = Some(server.clone());
        self.connection.receipts.waiting = false;
        for (origin, event) in std::mem::take(&mut self.connection.receipts.deferred) {
            if origin.as_ref() == Some(&server) {
                changed |= self.apply(client, event, tx);
            } else if matches!(&event, Event::OrganizationOperation { operation, .. } if self.link.creating == Some(*operation))
            {
                changed |= self.retire_session_creation();
            } else if let Event::TerminalSpawned { request_id, .. } = &event
                && self.connection.popup.owns_request(*request_id)
            {
                self.close_popup(client, false);
                changed = true;
            } else if self.owns_placement_receipt(&event) {
                changed |= self.cancel_old_placements(client);
            }
        }
        changed
    }

    fn owns_placement_receipt(&self, event: &Event) -> bool {
        match event {
            Event::TerminalSpawned { request_id, .. } => {
                self.connection.pending_spawns.contains(request_id)
                    || self.connection.pending_splits.contains_key(request_id)
                    || self.connection.popup.owns_request(*request_id)
            }
            Event::OrganizationOperation { operation, .. } => {
                self.connection.layout_ops.contains(operation)
                    || self.owns_quick_move(*operation)
                    || self.owns_sidebar_move(*operation)
            }
            _ => false,
        }
    }

    fn settle_failed_receipts(&mut self, client: &Client, tx: &mut Tx) -> bool {
        let mut changed = false;
        for (server, event) in std::mem::take(&mut self.connection.receipts.deferred) {
            match event {
                Event::TerminalSpawned {
                    terminal_id: None, ..
                } => {
                    changed |= self.apply(client, event, tx);
                }
                Event::OrganizationOperation { operation, outcome }
                    if !outcome.succeeded() && self.link.creating == Some(operation) =>
                {
                    changed |= self.session_creation_outcome(client, operation, &outcome);
                }
                Event::OrganizationOperation { operation, outcome }
                    if !outcome.succeeded() && self.connection.status != Status::Attached =>
                {
                    // Failure can settle now, but must not retry a placement
                    // against the cached identity while HELLO is outstanding.
                    changed |= self
                        .abandon_layout(operation, &crate::desk::outcome::outcome_words(&outcome));
                    changed |= self.quick_move_outcome(client, operation, &outcome);
                    changed |= self.sidebar_move_outcome(client, operation, &outcome);
                }
                other => self.connection.receipts.deferred.push((server, other)),
            }
        }
        changed
    }

    fn cancel_old_placements(&mut self, client: &Client) -> bool {
        let popup = self.retire_stale_popup(client);
        let quick = self.cancel_quick_move("the server incarnation could not be verified");
        let sidebar = self.cancel_sidebar_moves();
        // A divider ratio or session order written ahead goes with them;
        // neither is a placement to report.
        self.connection.divider.forget();
        self.connection.reorder.forget_written();
        let pending = !self.connection.pending_spawns.is_empty()
            || !self.connection.pending_splits.is_empty()
            || !self.connection.layout_ops.is_empty()
            || self.splits_waiting();
        self.connection.pending_spawns.clear();
        self.connection.pending_splits.clear();
        self.connection.resources.starting.clear();
        self.connection
            .spawn_servers
            .retain(|request, _| self.connection.popup.owns_request(*request));
        self.connection.layout_ops.clear();
        self.connection.unplaced_splits.clear();
        self.connection.split_write = None;
        if pending {
            self.say(NoticeKind::Error, "Pending pane and layout changes were cancelled: the server restarted or couldn't be checked. Check the server’s panes in the palette before trying again; a mirror may already be running.");
        }
        pending | quick | sidebar | popup
    }
}
