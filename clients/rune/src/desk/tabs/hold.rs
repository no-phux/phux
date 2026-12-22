//! Undo Close the server keeps (`features_ext2.UNDO_CLOSE`): a closed pane,
//! tab or session leaves the layout at once, but the server keeps its
//! programs running for the time limit set here, so Cmd+Shift+T, the toast's
//! Undo, a phone or `phux reopen` can put it back. This window remembers
//! only what to offer back; the server frees what nobody reopens.

use std::time::Duration;

use phux_protocol::ids::{ResourceId, SessionKey};
use phux_protocol::text::quoted;
use phux_protocol::wire::frame::{CommandResult, CommandValue, SessionLifetime};

use super::reopen::{Closed, Kind};
use crate::desk::{Desk, NoticeKind};

/// The time limits Settings offers, in seconds; 0 is off.
pub(crate) const UNDO_CLOSE_SECS: [u32; 6] = [0, 30, 60, 120, 300, 600];
const DEFAULT_SECS: u32 = 60;

/// Why Cmd+Shift+T found nothing.
pub(crate) const NOTHING: &str = "Nothing to reopen. A pane whose program exited, or that closed past the time limit, \
     can't come back.";

impl Desk {
    /// How long a closed pane, tab or session can be reopened, in seconds.
    pub fn undo_close_secs(&self) -> u32 {
        (self.prefs.get::<u32>("undo_close_secs")).map_or(DEFAULT_SECS, |secs| secs.min(600))
    }

    pub fn set_undo_close_secs(&mut self, secs: u32) {
        let _ = self.prefs.set("undo_close_secs", &secs.min(600));
    }

    /// Whether closing a session's last tab leaves it open and empty, as
    /// opposed to closing the session.
    pub fn keeps_empty_sessions(&self) -> bool {
        self.prefs.get("keep_empty_sessions").unwrap_or(true)
    }

    pub fn set_keeps_empty_sessions(&mut self, keep: bool) {
        let _ = self.prefs.set("keep_empty_sessions", &keep);
    }

    /// The time limit, when it is on and the server can hold closes.
    fn undo_grace(&self) -> Option<Duration> {
        let secs = self.undo_close_secs();
        let client = self.connection.client.as_ref()?;
        (secs > 0 && client.with_control(|c| c.undo_close_supported()))
            .then(|| Duration::from_secs(u64::from(secs)))
    }

    /// The terminals of `key` in the current topology, in listing order.
    pub(crate) fn session_panes(&self, key: SessionKey) -> Vec<ResourceId> {
        let Some(topology) = self.connection.topology.as_ref() else {
            return Vec::new();
        };
        let Some(session) = topology.session_keyed(&key) else {
            return Vec::new();
        };
        (topology.panes.iter())
            .filter(|pane| pane.session_id == session.id)
            .map(|pane| pane.terminal_id.clone())
            .collect()
    }

    /// How long a close of `ids` could be undone, in seconds; `None` when
    /// it would end them at once.
    pub(crate) fn undo_secs(&self, ids: &[ResourceId]) -> Option<u32> {
        let local = !ids.is_empty() && ids.iter().all(ResourceId::is_local);
        (local && self.undo_grace().is_some()).then(|| self.undo_close_secs())
    }

    /// The session the panes `ids` are in, whichever is on screen.
    fn session_of_closing(&self, ids: &[ResourceId]) -> Option<SessionKey> {
        let topology = self.connection.topology.as_ref()?;
        let pane = ids.iter().find_map(|id| topology.pane(id))?;
        topology.session(pane.session_id)?.key
    }

    /// Whether closing `ids` leaves the session `key` no pane, counting out
    /// those already closing. One in no tab, or stacked behind another, is
    /// still there.
    fn empties(&self, key: SessionKey, ids: &[ResourceId]) -> bool {
        let panes = self.session_panes(key);
        !panes.is_empty()
            && (panes.iter()).all(|pane| ids.contains(pane) || self.recently_closed(pane))
    }

    /// Hold each of `closes` (a tab's terminals, or panes of one) on the
    /// server, each reopened on its own. Closing its every pane closes the
    /// session instead unless empty sessions are kept. False, with nothing
    /// sent, when the server can't hold them.
    pub(in crate::desk) fn hold_closes(&mut self, closes: &[Vec<ResourceId>]) -> bool {
        let ids = closes.concat();
        let Some(client) = self.connection.client.clone() else {
            return false;
        };
        let Some(session) = (self.session_of_closing(&ids))
            .or_else(|| self.selected_key())
            .filter(|_| !ids.is_empty())
        else {
            return false;
        };
        // Only tells a tab from a pane, so a layout not read yet must not
        // cost the undo the question promised.
        let doc = client.organization().arrangement_document(&session);
        let doc = doc.map_or_default(|held| held.2);
        let tabs: Vec<_> = (closes.iter())
            .map(|ids| self.whole_tab_index(&doc, ids).is_some())
            .collect();
        if !self.keeps_empty_sessions() && self.empties(session, &ids) {
            return self.hold_session(session) || self.end_session_now(&client, session);
        }
        let Some(grace) = self
            .undo_grace()
            .filter(|_| ids.iter().all(ResourceId::is_local))
        else {
            return false;
        };
        let mut held = Vec::new();
        for (ids, tab) in closes.iter().zip(tabs) {
            if client
                .with_control(|c| c.hold_close(ids.clone(), grace, false))
                .is_none()
            {
                break;
            }
            let kind = if tab { Kind::Tab } else { Kind::Pane };
            held.push(Closed::held(
                session,
                kind,
                ids.clone(),
                self.clock + grace.as_secs_f64(),
            ));
        }
        if held.is_empty() {
            return false;
        }
        let text = self.closed_text(&held);
        self.leave_closed(&client, &ids);
        self.connection.tabs.closed.extend(held);
        self.offer_undo(&text);
        true
    }

    /// Ask the server to hold every terminal of the session `key`, which
    /// closes with them when the time limit ends. True once asked: the
    /// session stays listed until the server says it holds it
    /// ([`Self::session_held`]).
    pub(in crate::desk) fn hold_session(&mut self, key: SessionKey) -> bool {
        let (Some(grace), Some(client)) = (self.undo_grace(), self.connection.client.clone())
        else {
            return false;
        };
        if self.is_ending(key) {
            return true;
        }
        let ids = self.session_panes(key);
        if ids.is_empty() || !ids.iter().all(ResourceId::is_local) {
            return false;
        }
        let Some(request) = client.with_control(|c| c.hold_close(ids.clone(), grace, true)) else {
            return false;
        };
        self.follow_hold(request, key, ids, grace);
        true
    }

    /// The server holds the session `key` for `grace`: until that ends this
    /// window lists it nowhere, and can reopen it.
    pub(in crate::desk) fn session_held(
        &mut self,
        client: &phux_client_runtime::Client,
        key: SessionKey,
        ids: Vec<ResourceId>,
        grace: Duration,
    ) {
        let name = (self.connection.topology.as_ref())
            .and_then(|topology| topology.session_keyed(&key))
            .map_or_else(String::new, |session| session.name.clone());
        let selected = self.selected_key() == Some(key);
        let until = self.clock + grace.as_secs_f64();
        let closed_slots = self.closing_slots(&ids);
        let closed = Closed::held(key, Kind::Session, ids, until);
        self.connection.tabs.closed.push(closed);
        self.connection
            .tabs
            .recent
            .retain(|id| !closed_slots.contains(id));
        self.forget_zoom(&closed_slots);
        self.retire_closed_views(client, &closed_slots);
        if let Some(topology) = self.connection.topology.as_mut() {
            topology.sessions.retain(|s| s.key != Some(key));
        }
        if selected {
            self.close_shown(client, &closed_slots);
            // The phone shows one session: it lands on Sessions, where the
            // rest are, rather than in whichever comes next.
            if self.phone.is_some() {
                self.park_phone_on_sessions();
            } else {
                self.step_session(0);
            }
        }
        self.drop_closed_slots(&closed_slots);
        self.offer_undo(&format!("Closed session {}", quoted(&name)));
    }

    /// "Closing last tab: Close session" with no time limit to wait out.
    /// False when the server can't, so the tab closes as before.
    fn end_session_now(&mut self, client: &phux_client_runtime::Client, key: SessionKey) -> bool {
        self.ask_to_end(client, key).is_ok()
    }

    /// The lifetime a new session gets: one that closes with its last tab
    /// when Closing last tab says so.
    pub(in crate::desk) fn new_session_lifetime(&self) -> SessionLifetime {
        if self.keeps_empty_sessions() {
            SessionLifetime::Persistent
        } else {
            SessionLifetime::Ephemeral
        }
    }

    /// Off screen at once: the server's layout follows.
    fn leave_closed(&mut self, client: &phux_client_runtime::Client, ids: &[ResourceId]) {
        let closed_slots = self.closing_slots(ids);
        let shown = self
            .shown_resource()
            .is_some_and(|id| closed_slots.contains(id));
        let next = shown.then(|| self.after_closing(&closed_slots)).flatten();
        self.connection
            .tabs
            .recent
            .retain(|id| !closed_slots.contains(id));
        self.forget_zoom(&closed_slots);
        self.retire_closed_views(client, &closed_slots);
        if shown {
            self.close_shown(client, &closed_slots);
            if let Some(next) = next {
                self.want_automatic(next);
            }
        }
        self.drop_closed_slots(&closed_slots);
    }

    /// What the toast says about `held`.
    fn closed_text(&self, held: &[Closed]) -> String {
        let [one] = held else {
            return format!("Closed {} tabs", held.len());
        };
        let first = one.terminals.first();
        match one.kind {
            Kind::Pane => {
                let label = first
                    .and_then(|id| self.addressable_of(id))
                    .map(|r| r.label);
                label.map_or_else(
                    || "Closed pane".to_owned(),
                    |l| format!("Closed {}", quoted(&l)),
                )
            }
            _ => (self.connection.tabs.list.iter())
                .find(|tab| first.is_some_and(|id| tab.holds(id)))
                .map_or_else(
                    || "Closed tab".to_owned(),
                    |tab| format!("Closed {}", quoted(self.tab_label(tab))),
                ),
        }
    }

    /// Ask the server to put `closed` back; the reply shows it.
    pub(super) fn reopen_held(&mut self, closed: &Closed) {
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        // Each comes back on a fresh view: one closed with the tab may hold
        // a view request that ended with it.
        for id in &closed.terminals {
            self.connection.view_intents.remove(id);
        }
        // A session this window stopped listing is listed again.
        if let Some(topology) = client.topology() {
            self.connection.topology = Some(topology);
        }
        self.hide_held_sessions();
        let ids = closed.terminals.clone();
        self.request_reopen(client.with_control(|c| c.reopen_closed(ids)));
    }

    /// Cmd+Shift+T with nothing closed here: the server's newest close,
    /// from another window or device. False when the server keeps none.
    pub(super) fn reopen_newest(&mut self) -> bool {
        let Some(client) = self.connection.client.clone() else {
            return false;
        };
        let request = client.with_control(|c| c.reopen_closed(Vec::new()));
        request.is_some() && {
            self.request_reopen(request);
            true
        }
    }

    fn request_reopen(&mut self, request: Option<u32>) {
        if request.is_none() {
            self.say(
                NoticeKind::Error,
                "Couldn't reopen: the connection isn't ready.",
            );
        }
        self.connection.tabs.reopening = request;
    }

    /// The server's answer to a reopen: show what came back.
    pub(in crate::desk) fn reopen_result(
        &mut self,
        request_id: u32,
        result: &CommandResult,
    ) -> bool {
        if self.connection.tabs.reopening != Some(request_id) {
            return false;
        }
        self.connection.tabs.reopening = None;
        let CommandResult::OkWith(CommandValue::ResourceId(id)) = result else {
            self.say(NoticeKind::Info, NOTHING);
            return true;
        };
        self.connection.view_intents.remove(id);
        let session = (self.connection.topology.as_ref())
            .and_then(|t| t.pane(id))
            .map(|pane| pane.session_name.clone());
        if let Some(session) = session {
            self.forget_zoom(std::slice::from_ref(id));
            self.show(id, &session);
        }
        true
    }

    /// Leave sessions waiting out their time limit out of what this window
    /// lists.
    pub(in crate::desk) fn hide_held_sessions(&mut self) {
        let held: Vec<_> = (self.connection.tabs.closed.iter())
            .filter(|c| c.kind == Kind::Session)
            .map(|c| c.session)
            .collect();
        if let Some(topology) = self.connection.topology.as_mut() {
            topology
                .sessions
                .retain(|s| s.key.is_none_or(|key| !held.contains(&key)));
        }
    }
}
