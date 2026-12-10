//! Connection, server-incarnation, and off-screen retirement for [`Live`].

use std::sync::Arc;
use std::sync::mpsc::channel;

use phux_client_runtime::Client;
use phux_protocol::ids::ResourceId;

use super::Live;

impl Live {
    /// Start over when the window's phux client or its server incarnation is
    /// not the one the held state came through: every connection, credential,
    /// and queued endpoint answer drops immediately. `None -> Some(server)` on
    /// the same client adopts the initial `HELLO` identity without retiring
    /// state, and a transient `None` server id keeps the held incarnation.
    /// True whenever the connection or incarnation changed, even if all
    /// timeline panes are hidden: the caller must also retire retained
    /// transcripts and connection state.
    pub(in crate::features::opencode) fn keep(
        &mut self,
        client: Option<&Arc<Client>>,
        server: Option<&[u8]>,
    ) -> bool {
        let same_client = match (&self.client, client) {
            (Some(held), Some(client)) => std::ptr::eq(held.as_ptr(), Arc::as_ptr(client)),
            (None, None) => true,
            _ => false,
        };
        if same_client {
            if client.is_none() {
                return false;
            }
            if self.server.is_none() {
                self.server = server.map(<[u8]>::to_vec);
                return false;
            }
            if server.is_none() || self.server.as_deref() == server {
                return false;
            }
        }
        *self = Self {
            client: client.map(Arc::downgrade),
            server: client.and(server).map(<[u8]>::to_vec),
            answers: channel(),
            next_ask: self.next_ask,
            next_conn: self.next_conn,
            ..Self::default()
        };
        true
    }

    /// Whether `keep(client, server)` would retire an established client or
    /// server incarnation in favor of a different live client or server
    /// incarnation (never for initial `None -> Some`, same-incarnation
    /// reconnect, or transient missing `server`).
    pub(in crate::features::opencode) fn incarnation_changed(
        &self,
        client: Option<&Arc<Client>>,
        server: Option<&[u8]>,
    ) -> bool {
        let same_client = match (&self.client, client) {
            (Some(held), Some(client)) => std::ptr::eq(held.as_ptr(), Arc::as_ptr(client)),
            (None, None) => true,
            _ => false,
        };
        if !same_client {
            return self.client.is_some() && client.is_some();
        }
        client.is_some()
            && self.server.is_some()
            && server.is_some()
            && self.server.as_deref() != server
    }

    /// Drop every connection, credential, tracked pane, and queued answer.
    pub(in crate::features::opencode) fn reset(&mut self) {
        *self = Self {
            next_ask: self.next_ask,
            next_conn: self.next_conn,
            ..Self::default()
        };
    }

    /// Drop every tracked pane, connection, credential, and queued answer
    /// while preserving the currently bound `(client, server)` identity.
    pub(in crate::features::opencode) fn clear_panes(&mut self) {
        self.panes.clear();
        self.conns.clear();
        let had_asks = !self.asks.is_empty();
        self.asks.clear();
        if had_asks {
            self.answers = channel();
        }
    }

    /// Prune tracked panes no longer in `shown`, dropping unused connections
    /// and queued answers without admitting new panes.
    pub(in crate::features::opencode) fn retain_panes(
        &mut self,
        shown: &[(ResourceId, String)],
    ) -> bool {
        let before = self.panes.len();
        self.panes
            .retain(|id, _| shown.iter().any(|(on, _)| on == id));
        let changed = self.panes.len() != before;
        let asks_before = self.asks.len();
        self.asks.retain(|id, _| self.panes.contains_key(id));
        if asks_before > 0 && self.asks.is_empty() {
            self.answers = channel();
        }
        self.prune();
        changed
    }

    /// Whether `id` is currently tracked by this live connection.
    pub(in crate::features::opencode) fn tracks(&self, id: &ResourceId) -> bool {
        self.panes.contains_key(id)
    }

    /// Whether any pane is currently tracked by this live connection.
    pub(in crate::features::opencode) fn has_panes(&self) -> bool {
        !self.panes.is_empty()
    }

    /// Whether any open OpenCode server connection is held.
    pub(in crate::features::opencode) fn has_conns(&self) -> bool {
        !self.conns.is_empty()
    }
}
