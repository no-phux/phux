//! Recently closed panes, tabs and sessions: one leaves the layout at once,
//! but its terminals keep running, so Cmd+Shift+T can put it back as it
//! was. A server with Undo Close keeps them for the time limit (`hold`);
//! with an older one this window hides a closed tab itself for [`GRACE`]
//! seconds. Past that they are closed for real.

use std::time::Duration;

use phux_client_core::layout::{ArrangementDoc, Group, kill_pane};
use phux_client_runtime::Client;
use phux_client_runtime::control::Status;
use phux_protocol::ids::{ResourceId, SessionKey};
use rune::Tx;

use crate::desk::layout::Held;
use crate::desk::{Desk, NoticeKind};

/// How long a closed tab's terminals wait to be reopened, in seconds: as
/// long as the toast that offers it back ([`NoticeKind::Tip`]) stays.
pub(crate) const GRACE: f64 = 30.0;

/// What the phone says once a pane, tab or session closes.
pub(crate) const TAB_CLOSED: &str = "Tab closed";
const PANE_CLOSED: &str = "Pane closed";
const SESSION_CLOSED: &str = "Session closed";
pub(crate) const UNDO: &str = "Undo";

/// What a close took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Pane,
    Tab,
    Session,
}

/// A close waiting out its grace.
#[derive(Debug, Clone)]
pub(super) struct Closed {
    pub(super) session: SessionKey,
    /// The tab and where it stood, for one this window hid itself; `None`
    /// for one the server holds, which puts it back.
    group: Option<(Group, usize)>,
    pub(super) kind: Kind,
    pub(super) terminals: Vec<ResourceId>,
    /// The window clock past which it can't come back.
    until: f64,
}

impl Closed {
    pub(crate) fn holds(&self, id: &ResourceId) -> bool {
        self.terminals.contains(id)
    }

    /// A close the server holds.
    pub(super) const fn held(
        session: SessionKey,
        kind: Kind,
        terminals: Vec<ResourceId>,
        until: f64,
    ) -> Self {
        Self {
            session,
            group: None,
            kind,
            terminals,
            until,
        }
    }
}

impl Desk {
    /// Close terminals a person asked to close. When they are a whole tab
    /// and another tab remains, the tab is only hidden until its grace ends.
    pub(in crate::desk) fn retire_terminals(&mut self, ids: Vec<ResourceId>) -> bool {
        let ids: Vec<_> = ids.into_iter().filter(|id| !self.is_document(id)).collect();
        if self.hold_closes(std::slice::from_ref(&ids))
            || self.hide_closed_tabs(std::slice::from_ref(&ids))
        {
            return true;
        }
        self.request_terminal_close(ids)
    }

    /// Close several whole tabs at once, each hidden for its own grace (so
    /// Cmd+Shift+T brings them back one by one, leftmost first) while
    /// another tab remains; otherwise their terminals close outright.
    pub(in crate::desk) fn retire_tabs(&mut self, tabs: Vec<Vec<ResourceId>>) {
        let tabs: Vec<Vec<_>> = (tabs.into_iter())
            .map(|tab| tab.into_iter().filter(|id| !self.is_document(id)).collect())
            .filter(|tab: &Vec<_>| !tab.is_empty())
            .collect();
        if tabs.is_empty() || self.hold_closes(&tabs) || self.hide_closed_tabs(&tabs) {
            return;
        }
        self.request_terminal_close(tabs.concat());
    }

    /// Whether `id` belongs to a closed tab still in its grace.
    pub(crate) fn recently_closed(&self, id: &ResourceId) -> bool {
        self.connection.tabs.closed.iter().any(|c| c.holds(id))
    }

    /// Include companions even when only a pending switch references them.
    /// A close can arrive after topology lost the parent; the remembered
    /// projection still identifies its leaf unless the ID has been reused.
    pub(in crate::desk) fn closing_slots(&self, ids: &[ResourceId]) -> Vec<ResourceId> {
        let mut closed = ids.to_vec();
        let topology = self.connection.topology.as_ref();
        for agent in topology.into_iter().flat_map(|top| &top.agent_sessions) {
            if agent.parent.as_ref().is_some_and(|p| ids.contains(p))
                && self.companion(&agent.id).is_some()
                && !closed.contains(&agent.id)
            {
                closed.push(agent.id.clone());
            }
        }
        for parent in ids {
            if let Some((view, native)) = self.connection.tabs.presentations.get(parent)
                && !closed.contains(view)
                && topology.is_none_or(|top| {
                    top.agent_sessions
                        .iter()
                        .find(|a| &a.id == view)
                        .is_none_or(|a| {
                            a.parent.as_ref() == Some(parent)
                                && a.native_id.as_ref() == Some(native)
                        })
                })
            {
                closed.push(view.clone());
            }
        }
        closed
    }

    /// Take every closed slot's leaf out of the layout ahead of a refresh.
    pub(in crate::desk) fn drop_closed_slots(&mut self, closed: &[ResourceId]) {
        for id in closed {
            self.drop_leaf(id);
        }
    }

    /// Forget presentations and retained views of `closed` slots, releasing
    /// their leases. False when no retained entry was removed.
    pub(in crate::desk) fn retire_closed_views(
        &mut self,
        client: &Client,
        closed: &[ResourceId],
    ) -> bool {
        self.connection
            .tabs
            .presentations
            .retain(|parent, (view, _)| !closed.contains(parent) && !closed.contains(&*view));
        let mut removed = false;
        for id in closed {
            if let Some(view) = self.connection.others.remove(id) {
                if let Some(view) = view {
                    let _ = client.destroy_view(view);
                }
                removed = true;
            }
        }
        removed
    }

    /// Where the group that holds exactly `ids` (documents aside) stands.
    pub(super) fn whole_tab_index(
        &self,
        doc: &ArrangementDoc,
        ids: &[ResourceId],
    ) -> Option<usize> {
        let mut closing = ids.to_vec();
        closing.sort();
        (0..doc.groups.len()).position(|index| {
            let mut held: Vec<_> = (doc.panes_in(index).into_iter())
                .filter(|id| !self.is_document(id))
                .collect();
            held.sort();
            held == closing
        })
    }

    /// Hide whole tabs for their grace with one arrangement write. False,
    /// with nothing written, when any of them can't be hidden.
    fn hide_closed_tabs(&mut self, tabs: &[Vec<ResourceId>]) -> bool {
        // With Undo off nothing brings the tab back, so it ends now.
        if self.undo_close_secs() == 0 {
            return false;
        }
        let ids = tabs.concat();
        if tabs.iter().any(Vec::is_empty) || !ids.iter().all(ResourceId::is_local) {
            return false;
        }
        let Some(client) = self.connection.client.clone() else {
            return false;
        };
        let Some((base, mut doc)) = self.arrangement(&client) else {
            return false;
        };
        let found: Option<Vec<_>> = (tabs.iter())
            .map(|tab| Some((self.whole_tab_index(&doc, tab)?, tab.clone())))
            .collect();
        let Some(mut found) = found else {
            return false;
        };
        // Highest first, so each removal leaves the lower places standing,
        // and the stack pops the leftmost back first.
        found.sort_by_key(|(index, _)| std::cmp::Reverse(*index));
        found.dedup_by_key(|(index, _)| *index);
        // These close outright: the last tab (an empty session has nothing
        // to show), and a pane with slot tabs stacked behind it (the slot is
        // not part of the group to put back).
        let stacked = (doc.slots.iter()).any(|slot| slot.strip.iter().any(|id| ids.contains(id)));
        if found.len() != tabs.len() || doc.groups.len() <= found.len() || stacked {
            return false;
        }
        let found_len = found.len();
        let mut closed = Vec::with_capacity(found.len());
        for (index, terminals) in found {
            let group = doc.groups.remove(index);
            if doc.active > index || doc.active == doc.groups.len() {
                doc.active = doc.active.saturating_sub(1);
            }
            closed.push(Closed {
                session: base.session,
                group: Some((group, index)),
                kind: Kind::Tab,
                terminals,
                until: self.clock + GRACE,
            });
        }
        if self.submit_arrangement(&client, base, &doc).is_err() {
            return false;
        }
        let closed_slots = self.closing_slots(&ids);
        let shown = self
            .shown_resource()
            .is_some_and(|id| closed_slots.contains(id));
        let next = shown.then(|| self.after_closing(&closed_slots)).flatten();
        // The toast names the tab when it is the only one waiting.
        let name =
            closed
                .first()
                .and_then(|c| c.group.as_ref())
                .map_or_else(String::new, |(g, _)| {
                    (self.connection.tabs.list.iter())
                        .find(|tab| tab.id == g.id)
                        .map_or_else(|| g.name.clone(), |tab| self.tab_label(tab))
                });
        let tabs = &mut self.connection.tabs;
        tabs.recent.retain(|id| !closed_slots.contains(id));
        tabs.closed.extend(closed);
        self.forget_zoom(&closed_slots);
        self.retire_closed_views(&client, &closed_slots);
        if shown {
            self.close_shown(&client, &closed_slots);
            if let Some(next) = next {
                self.want_automatic(next);
            }
        }
        self.refresh_layout(&client);
        let text = match found_len {
            1 => format!("Closed {}", phux_protocol::text::quoted(&name)),
            n => format!("Closed {n} tabs"),
        };
        self.offer_undo(&text);
        true
    }

    /// On a phone, offer a touch Undo until the newest close expires.
    /// Desktop closes stay silent; the menu and Cmd+Shift+T reopen them.
    pub(super) fn offer_undo(&mut self, _text: &str) {
        // Desktop closes are quiet. Undo remains in the menu, palette and
        // keyboard; a phone still needs its touch-only Undo affordance.
        if self.phone.is_none() {
            return;
        }
        self.retract_reopen();
        let newest = self.connection.tabs.closed.last();
        let secs = newest.map_or(GRACE, |c| c.until - self.clock);
        let said = match newest.map(|c| c.kind) {
            Some(Kind::Pane) => PANE_CLOSED,
            Some(Kind::Session) => SESSION_CLOSED,
            _ => TAB_CLOSED,
        };
        self.offer_for(secs, said, UNDO, Self::reopen_closed_tab, None);
    }

    /// Take the reopen toast down: nothing is left to reopen, or the tab
    /// already came back.
    fn retract_reopen(&mut self) {
        self.dismiss_notices(|notice| notice.action.is_some_and(|(label, _)| label == UNDO));
    }

    /// Cmd+Shift+T: the newest close still in its grace, back where it
    /// stood and shown; with none here, the server's newest.
    pub fn reopen_closed_tab(&mut self) {
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        self.retract_reopen();
        while let Some(closed) = self.connection.tabs.closed.pop() {
            let Some((group, index)) = closed.group.clone() else {
                return self.reopen_held(&closed);
            };
            let alive: Vec<_> = (closed.terminals.iter())
                .filter(|id| self.lists(id))
                .cloned()
                .collect();
            let Some(first) = alive.first().cloned() else {
                continue;
            };
            let org = client.organization();
            let Some((_, revision, mut doc, _)) = org.arrangement_document(&closed.session) else {
                continue;
            };
            let base = Held {
                session: closed.session,
                revision,
            };
            let mut group = group;
            group.state.tree = (closed.terminals.iter())
                .filter(|id| !alive.contains(id))
                .fold(group.state.tree, |tree, gone| {
                    tree.and_then(|t| kill_pane(&t, gone).ok().flatten())
                });
            let at = index.min(doc.groups.len());
            let focus = (self.connection.tabs.focus.get(&group.id))
                .filter(|id| alive.contains(id))
                .cloned()
                .unwrap_or(first);
            doc.groups.insert(at, group);
            doc.active = at;
            if let Err(error) = self.submit_arrangement(&client, base, &doc) {
                self.request_terminal_close(alive);
                return self.say(NoticeKind::Error, format!("Tab not reopened: {error}"));
            }
            let session = (self.connection.topology.as_ref())
                .and_then(|t| t.pane(&focus))
                .map(|pane| pane.session_name.clone());
            if let Some(session) = session {
                self.forget_zoom(&alive);
                self.show(&focus, &session);
            }
            self.refresh_layout(&client);
            return;
        }
        if !self.reopen_newest() {
            self.say(NoticeKind::Info, super::hold::NOTHING);
        }
    }

    /// Close the terminals of every closed tab whose grace is over, and wake
    /// for the next one.
    pub(in crate::desk) fn expire_closed_tabs(&mut self, tx: &mut Tx) {
        if self.connection.tabs.closed.is_empty() || self.connection.status != Status::Attached {
            return;
        }
        let now = self.clock;
        let (over, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.connection.tabs.closed)
            .into_iter()
            .partition(|c| c.until <= now);
        self.connection.tabs.closed = waiting;
        if !over.is_empty() && self.connection.tabs.closed.is_empty() {
            self.retract_reopen();
        }
        self.close_hidden(over);
        if let Some(next) = (self.connection.tabs.closed.iter())
            .map(|c| c.until)
            .reduce(f64::min)
        {
            tx.wake_after(Duration::from_secs_f64((next - now).max(0.0)));
        }
    }

    /// Close every closed tab's terminals now: the window is going away,
    /// or a phone app is leaving the screen, where iOS may end it before
    /// any grace runs out and leave the terminals running unseen.
    pub fn flush_closed_tabs(&mut self) {
        let all = std::mem::take(&mut self.connection.tabs.closed);
        self.retract_reopen();
        self.close_hidden(all);
    }

    /// Close what this window hid itself; the server frees what it holds.
    fn close_hidden(&mut self, closed: Vec<Closed>) {
        let ids: Vec<_> = (closed.into_iter())
            .filter(|c| c.group.is_some())
            .flat_map(|c| c.terminals)
            .filter(|id| self.lists(id))
            .collect();
        if !ids.is_empty() {
            self.request_terminal_close(ids);
        }
    }
}
