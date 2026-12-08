//! Recently closed tabs: a closed tab leaves the layout at once, but its
//! terminals keep running for [`GRACE`] seconds, so Cmd+Shift+T can put the
//! tab back as it was. Past that they are closed for real.

use std::time::Duration;

use phux_client_core::layout::{Group, kill_pane, leaves};
use phux_client_runtime::control::Status;
use phux_protocol::ids::{ResourceId, SessionKey};
use rune::Tx;

use crate::desk::{Desk, NoticeKind};

/// How long a closed tab's terminals wait to be reopened, in seconds.
pub(crate) const GRACE: f64 = 30.0;

/// What the phone says once a tab closes, and how long it offers Undo.
pub(crate) const TAB_CLOSED: &str = "Tab closed";
const UNDO_SECS: f64 = 4.0;

/// A closed tab waiting out its grace.
#[derive(Debug, Clone)]
pub(super) struct Closed {
    session: SessionKey,
    group: Group,
    /// Where the tab stood, to put it back there.
    index: usize,
    terminals: Vec<ResourceId>,
    /// The window clock past which its terminals are closed.
    until: f64,
}

impl Closed {
    pub(crate) fn holds(&self, id: &ResourceId) -> bool {
        self.terminals.contains(id)
    }
}

impl Desk {
    /// Close terminals a person asked to close. When they are a whole tab
    /// and another tab remains, the tab is only hidden until its grace ends.
    pub(in crate::desk) fn retire_terminals(&mut self, ids: Vec<ResourceId>) -> bool {
        if self.hide_closed_tab(&ids) {
            return true;
        }
        self.request_terminal_close(ids)
    }

    /// Whether `id` belongs to a closed tab still in its grace.
    pub(crate) fn recently_closed(&self, id: &ResourceId) -> bool {
        self.connection.tabs.closed.iter().any(|c| c.holds(id))
    }

    fn hide_closed_tab(&mut self, ids: &[ResourceId]) -> bool {
        if ids.is_empty() || !ids.iter().all(ResourceId::is_local) {
            return false;
        }
        let Some(client) = self.connection.client.clone() else {
            return false;
        };
        let Some((session, mut doc)) = self.arrangement(&client) else {
            return false;
        };
        let whole_tab = |group: &Group| {
            let mut held: Vec<_> = (group.state.tree.iter().flat_map(leaves))
                .filter(|id| !self.is_document(id))
                .collect();
            held.sort();
            let mut closing = ids.to_vec();
            closing.sort();
            held == closing
        };
        let Some(index) = doc.groups.iter().position(whole_tab) else {
            return false;
        };
        // These close outright: the last tab (an empty session has nothing
        // to show), and a pane with slot tabs stacked behind it (the slot is
        // not part of the group to put back).
        let stacked = (doc.slots.iter()).any(|slot| slot.strip.iter().any(|id| ids.contains(id)));
        if doc.groups.len() < 2 || stacked {
            return false;
        }
        let group = doc.groups.remove(index);
        if doc.active > index || doc.active == doc.groups.len() {
            doc.active = doc.active.saturating_sub(1);
        }
        if self.submit_arrangement(&client, session, &doc).is_err() {
            return false;
        }
        let shown = self.shown_resource().is_some_and(|s| ids.contains(s));
        let next = shown.then(|| self.after_closing(ids)).flatten();
        let tabs = &mut self.connection.tabs;
        tabs.recent.retain(|id| !ids.contains(id));
        tabs.closed.push(Closed {
            session,
            group,
            index,
            terminals: ids.to_vec(),
            until: self.clock + GRACE,
        });
        if shown {
            self.close_shown(&client, ids);
            if let Some(next) = next {
                self.want_automatic(next);
            }
        }
        self.refresh_layout(&client);
        // A phone has no Cmd+Shift+T: the undo is a pill for a moment.
        if self.phone.is_some() {
            self.offer_for(UNDO_SECS, TAB_CLOSED, "Undo", Self::reopen_closed_tab);
        }
        true
    }

    /// Cmd+Shift+T: the newest closed tab still in its grace, back where it
    /// stood and shown.
    pub fn reopen_closed_tab(&mut self) {
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        while let Some(closed) = self.connection.tabs.closed.pop() {
            let alive: Vec<_> = (closed.terminals.iter())
                .filter(|id| self.lists(id))
                .cloned()
                .collect();
            let Some(first) = alive.first().cloned() else {
                continue;
            };
            let org = client.organization();
            let Some((_, _, mut doc, _)) = org.arrangement_document(&closed.session) else {
                continue;
            };
            let mut group = closed.group;
            group.state.tree = (closed.terminals.iter())
                .filter(|id| !alive.contains(id))
                .fold(group.state.tree, |tree, gone| {
                    tree.and_then(|t| kill_pane(&t, gone).ok().flatten())
                });
            let at = closed.index.min(doc.groups.len());
            let focus = (self.connection.tabs.focus.get(&group.id))
                .filter(|id| alive.contains(id))
                .cloned()
                .unwrap_or(first);
            doc.groups.insert(at, group);
            doc.active = at;
            if let Err(error) = self.submit_arrangement(&client, closed.session, &doc) {
                self.request_terminal_close(alive);
                return self.say(NoticeKind::Error, format!("Tab not reopened: {error}"));
            }
            let session = (self.connection.topology.as_ref())
                .and_then(|t| t.pane(&focus))
                .map(|pane| pane.session_name.clone());
            if let Some(session) = session {
                self.connection.zoomed = None;
                self.show(&focus, &session);
            }
            self.refresh_layout(&client);
            return;
        }
        self.say(NoticeKind::Info, "No recently closed tab to reopen.");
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
        self.close_hidden(all);
    }

    fn close_hidden(&mut self, closed: Vec<Closed>) {
        let ids: Vec<_> = (closed.into_iter())
            .flat_map(|c| c.terminals)
            .filter(|id| self.lists(id))
            .collect();
        if !ids.is_empty() {
            self.request_terminal_close(ids);
        }
    }
}
