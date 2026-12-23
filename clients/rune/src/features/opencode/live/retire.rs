//! Connection, server-incarnation, and off-screen retirement for [`Live`].

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use opencode_kit::client::Incoming;
use phux_client_runtime::Client;
use phux_protocol::ids::ResourceId;

use super::conn::Conn;
use super::{Delivery, Live, MAX_WARM_PANES, Pane, Reach, Stream, WARM_GRACE};
use crate::features::opencode::why::Why;

/// Bounded drain limit when harvesting write receipts from retiring connections.
const MAX_RETIRE_DRAIN: usize = 256;

/// Whether an incoming message is a write-delivery/settlement receipt that
/// should be folded even as its connection retires (without queueing new reads
/// or mutating transcripts/titles/docks).
fn is_retiring_receipt(m: &Incoming) -> bool {
    match m {
        Incoming::PromptAccepted { .. }
        | Incoming::SendFailed { .. }
        | Incoming::InterruptAcknowledged { .. }
        | Incoming::RequestReplied(_) => true,
        Incoming::Failed(error) => error.method != "GET",
        Incoming::Event { ty, .. } => matches!(
            ty.as_str(),
            "session.inbox.enqueued"
                | "session.inbox.delivered"
                | "session.inbox.cancelled"
                | "session.execution.succeeded"
                | "session.execution.failed"
                | "session.execution.interrupted"
        ),
        _ => false,
    }
}

impl Pane {
    fn warm_valid(
        conn: &Conn,
        native: &str,
        generation: u64,
        until: Instant,
        now: Instant,
    ) -> bool {
        until > now && conn.generation == generation && conn.sessions.contains(native)
    }

    fn resume(
        &mut self,
        conns: &mut HashMap<String, Conn>,
        now: Instant,
        changed: &mut bool,
    ) -> bool {
        let Reach::Warm {
            url,
            generation,
            until,
        } = &mut self.reach
        else {
            return true;
        };
        let Some(conn) = conns.get_mut(url) else {
            return false;
        };
        if !Self::warm_valid(conn, &self.native, *generation, *until, now) {
            return false;
        }
        if conn.stream == Stream::Down && conn.recheck.is_none() {
            conn.recheck = Some(now);
        }
        self.reach = Reach::Open {
            url: std::mem::take(url),
        };
        *changed = true;
        true
    }

    fn park(&mut self, conns: &HashMap<String, Conn>, now: Instant, changed: &mut bool) -> bool {
        if let Reach::Warm {
            url,
            generation,
            until,
        } = &self.reach
        {
            return conns.get(url).is_some_and(|conn| {
                Self::warm_valid(conn, &self.native, *generation, *until, now)
            });
        }
        let Reach::Open { url } = &mut self.reach else {
            return false;
        };
        let Some(conn) = conns.get(url) else {
            return false;
        };
        self.reach = Reach::Warm {
            url: std::mem::take(url),
            generation: conn.generation,
            until: now + WARM_GRACE,
        };
        *changed = true;
        true
    }
}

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
            next_ask: self.next_ask,
            next_conn: self.next_conn,
            ..Self::default()
        };
        true
    }

    /// Whether `keep(client, server)` would preserve current connections
    /// without resetting `Live`.
    pub(in crate::features::opencode) fn matches_source_or_adopts(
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
            return false;
        }
        client.is_none()
            || self.server.is_none()
            || server.is_none()
            || self.server.as_deref() == server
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
        self.asks.clear();
    }

    /// Single unified retirement & visibility pass: promotes valid generation-
    /// bound `Warm` panes back to `Open`, parks offscreen `Open` panes as
    /// read-only `Warm` for [`WARM_GRACE`] (capped at [`MAX_WARM_PANES`]),
    /// harvests receipt-only messages and retiring session ids from the exact
    /// set of connections/sessions actually being dropped, and optionally
    /// admits new shown panes.
    pub(super) fn sync_shown(
        &mut self,
        shown: &[(ResourceId, String)],
        listed: impl Fn(&ResourceId, &str) -> bool,
        now: Instant,
        allow_new: bool,
    ) -> (bool, Vec<Delivery>, HashSet<String>) {
        let mut changed = false;
        let before = self.panes.len();
        let conns = &mut self.conns;
        self.panes.retain(|id, pane| {
            let shown_match = shown.iter().find(|(on, _)| on == id);
            if let Some((_, native)) = shown_match {
                if native != &pane.native {
                    return false;
                }
                return pane.resume(conns, now, &mut changed);
            }
            listed(id, &pane.native) && pane.park(conns, now, &mut changed)
        });
        changed |= self.panes.len() != before;
        changed |= self.cap_warm_panes();
        let (receipts, retiring_sessions) = self.harvest_unfollowed_receipts();
        if allow_new {
            changed |= self.admit_new_panes(shown, now);
        }
        self.asks.retain(|id, _| {
            self.panes
                .get(id)
                .is_some_and(|p| !matches!(p.reach, Reach::Warm { .. }))
        });
        self.prune();
        (changed, receipts, retiring_sessions)
    }

    fn admit_new_panes(&mut self, shown: &[(ResourceId, String)], now: Instant) -> bool {
        let mut changed = false;
        for (id, native) in shown {
            if self.panes.contains_key(id) {
                continue;
            }
            let reach =
                id.host()
                    .map_or(Reach::Due { at: now, why: None }, |host| Reach::Stopped {
                        why: Why::Satellite(host.to_string()),
                    });
            self.panes.insert(
                id.clone(),
                Pane {
                    native: native.clone(),
                    reach,
                    tries: 0,
                },
            );
            changed = true;
        }
        changed
    }

    fn harvest_unfollowed_receipts(&self) -> (Vec<Delivery>, HashSet<String>) {
        let mut receipts = Vec::new();
        let mut retiring_sessions = HashSet::new();
        for (url, conn) in &self.conns {
            let follows = |pane: &Pane| pane.reach.follows(url, conn.generation);
            if !self.panes.values().any(follows) {
                Self::harvest_receipts(conn, &mut receipts);
            }
            for session in conn.sessions.iter() {
                let kept = self.panes.values().any(|pane| {
                    pane.reach.follows(url, conn.generation) && &pane.native == session
                });
                if !kept {
                    retiring_sessions.insert(session.clone());
                }
            }
        }
        (receipts, retiring_sessions)
    }

    /// Evict any offscreen `Warm` pane whose grace deadline elapsed at `now`,
    /// immediately dropping unused connections and credentials.
    #[cfg(test)]
    pub(in crate::features::opencode) fn evict_expired(&mut self, now: Instant) -> bool {
        let before = self.panes.len();
        self.panes
            .retain(|_, pane| !matches!(pane.reach, Reach::Warm { until, .. } if until <= now));
        let changed = self.panes.len() != before;
        if changed {
            self.prune();
        }
        changed
    }

    fn cap_warm_panes(&mut self) -> bool {
        let count = self
            .panes
            .values()
            .filter(|pane| matches!(&pane.reach, Reach::Warm { .. }))
            .count();
        if count <= MAX_WARM_PANES {
            return false;
        }
        let mut warm: Vec<(Instant, ResourceId)> = self
            .panes
            .iter()
            .filter_map(|(id, pane)| match pane.reach {
                Reach::Warm { until, .. } => Some((until, id.clone())),
                _ => None,
            })
            .collect();
        warm.sort_by_key(|(until, _)| *until);
        let overflow = warm.len() - MAX_WARM_PANES;
        for (_, id) in warm.into_iter().take(overflow) {
            self.panes.remove(&id);
        }
        true
    }

    /// Park offscreen open panes as read-only warm (revoking write access
    /// immediately) and prune non-open panes no longer in `shown`, returning
    /// harvested receipts and retiring sessions from dropped connections.
    pub(in crate::features::opencode) fn retain_panes(
        &mut self,
        shown: &[(ResourceId, String)],
        listed: impl Fn(&ResourceId, &str) -> bool,
        now: Instant,
    ) -> (bool, Vec<Delivery>, HashSet<String>) {
        self.sync_shown(shown, listed, now, false)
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

    /// Trigger any failed transcript read retries that are due at `now`.
    pub(in crate::features::opencode) fn due_reads(&mut self, now: Instant) -> bool {
        let mut fired = false;
        for conn in self.conns.values_mut() {
            fired |= conn.due_reads(now);
        }
        fired
    }

    /// Immediately retry loading messages for `session` (from the UI's Retry
    /// button or after a gapped streaming step ends).
    pub(in crate::features::opencode) fn retry_loading(&mut self, session: &str) -> bool {
        let mut retried = false;
        for conn in self.conns.values_mut() {
            if conn.sessions.contains(session) {
                conn.force_ask_messages(session);
                retried = true;
            }
        }
        retried
    }

    /// Transient or permanent message-load error currently active for `session`.
    pub(in crate::features::opencode) fn loading_error(&self, session: &str) -> Option<&str> {
        self.conns
            .values()
            .find_map(|conn| conn.loading_error(session))
    }

    /// Expedite transport-related retries when the Phux connection returns to
    /// `Attached` or the app resumes from the background.
    pub(in crate::features::opencode) fn expedite_transport(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for pane in self.panes.values_mut() {
            if let Reach::Due { at, why: Some(why) } = &mut pane.reach
                && why.transport_retryable()
                && *at > now
            {
                *at = now;
                pane.tries = 0;
                changed = true;
            }
        }
        for conn in self.conns.values_mut() {
            if conn.stream == Stream::Down {
                conn.rechecks = 0;
                conn.recheck = Some(now);
                changed = true;
            }
        }
        changed
    }

    /// Whether `id` may render a retained cached transcript for `native` while
    /// reconnecting or stopped. Once any pane has been authorized for `native`
    /// on this connection, only those exact resource ids may reuse its cache.
    pub(in crate::features::opencode) fn may_show_cached(
        &self,
        id: &ResourceId,
        native: &str,
    ) -> bool {
        let mut any_bound = false;
        for (bound_id, bound_native) in &self.ever_authorized {
            if bound_native != native {
                continue;
            }
            if bound_id == id {
                return true;
            }
            any_bound = true;
        }
        !any_bound
    }

    /// A local forward stopped: synchronously drop every connection targeting
    /// that released local port (revoking credentials, catalog workers, and
    /// write lanes), return already-arrived write receipts and affected
    /// sessions, and schedule an immediate re-ask for a fresh forward.
    pub(in crate::features::opencode) fn invalidate_forward(
        &mut self,
        local_port: u16,
        now: Instant,
    ) -> (Vec<Delivery>, HashSet<String>) {
        let v4 = format!("http://127.0.0.1:{local_port}");
        let v6 = format!("http://[::1]:{local_port}");
        let urls: HashSet<String> = self
            .conns
            .keys()
            .filter(|url| *url == &v4 || *url == &v6)
            .cloned()
            .collect();
        if urls.is_empty() {
            return (Vec::new(), HashSet::new());
        }
        let mut receipts = Vec::new();
        let mut sessions = HashSet::new();
        for url in &urls {
            if let Some(conn) = self.conns.remove(url) {
                sessions.extend(conn.sessions.iter().cloned());
                Self::harvest_receipts(&conn, &mut receipts);
            }
        }
        for (id, pane) in &mut self.panes {
            let affected = pane.reach.receipt_url().is_some_and(|u| urls.contains(u));
            if affected {
                self.asks.remove(id);
                pane.reach = Reach::Due {
                    at: now,
                    why: Some(Why::Forward("the local forward stopped".to_owned())),
                };
            }
        }
        (receipts, sessions)
    }

    /// Drain receipt-only messages from every live connection before a
    /// same-machine disconnect or lab-off reset.
    pub(in crate::features::opencode) fn drain_all_receipts(
        &self,
    ) -> (Vec<Delivery>, HashSet<String>) {
        let mut receipts = Vec::new();
        let mut sessions = HashSet::new();
        for conn in self.conns.values() {
            sessions.extend(conn.sessions.iter().cloned());
            Self::harvest_receipts(conn, &mut receipts);
        }
        (receipts, sessions)
    }

    fn harvest_receipts(conn: &Conn, out: &mut Vec<Delivery>) {
        for _ in 0..MAX_RETIRE_DRAIN {
            let Ok(m) = conn.inbox.try_recv() else {
                break;
            };
            if is_retiring_receipt(&m) {
                out.push((m, Arc::clone(&conn.sessions), conn.generation));
            }
        }
    }
}
