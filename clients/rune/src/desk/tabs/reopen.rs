//! Recently closed tabs retain their original execution authority for thirty
//! seconds. Reconnects and replacement activations never inherit that authority.

use std::time::Duration;

use phux_client_core::layout::{ArrangementDoc, Group, leaves};
use phux_client_runtime::Client;
use phux_protocol::ids::ResourceId;
use rune::Tx;

use crate::desk::{Desk, NoticeKind};

mod authority;
pub(super) use authority::Closed;

/// How long a closed tab's terminals wait to be reopened, in seconds.
pub(crate) const GRACE: f64 = 30.0;

impl Desk {
    pub(in crate::desk) fn retire_terminals(&mut self, ids: Vec<ResourceId>) -> bool {
        match self.hide_closed_tab(&ids) {
            Ok(true) => true,
            Ok(false) => self.request_terminal_close(ids),
            // A failed admission must not fall back to a fresh handle lookup.
            Err(()) => self.report_close_submission(None),
        }
    }

    /// Only the original execution is hidden, even before the next poll has
    /// discarded a stale queue entry.
    pub(crate) fn recently_closed(&self, id: &ResourceId) -> bool {
        let Some(client) = &self.connection.client else {
            return false;
        };
        client.with_control(|control| {
            self.connection.tabs.closed.iter().any(|closed| {
                closed.current(&self.connection, control) && closed.alive(control).contains(id)
            })
        })
    }

    fn closeable_tab(&self, doc: &ArrangementDoc, ids: &[ResourceId]) -> Option<usize> {
        if !Closed::eligible(doc, ids) {
            return None;
        }
        let mut closing = ids.to_vec();
        closing.sort();
        doc.groups.iter().position(|group| {
            let mut held: Vec<_> = group
                .state
                .tree
                .iter()
                .flat_map(leaves)
                .filter(|id| !self.is_document(id))
                .collect();
            held.sort();
            held == closing
        })
    }

    fn hide_closed_tab(&mut self, ids: &[ResourceId]) -> Result<bool, ()> {
        if ids.is_empty() || !ids.iter().all(ResourceId::is_local) {
            return Ok(false);
        }
        let client = self.connection.client.clone().ok_or(())?;
        let Some((session, doc)) = self.arrangement(&client) else {
            return Ok(false);
        };
        let Some(index) = self.closeable_tab(&doc, ids) else {
            return Ok(false);
        };
        let mut closed = Closed::capture(
            &self.connection,
            &client,
            session,
            doc.groups[index].clone(),
            index,
            ids.to_vec(),
            self.clock + GRACE,
        )
        .ok_or(())?;
        // Validation and the arrangement write share control ownership. Edit
        // the current document, never overwrite a sibling edit with our copy.
        let operation = client.with_control(|control| {
            closed.hide(&self.connection, control, self.shown_resource())
        })?;
        self.connection.layout_ops.insert(operation);
        self.finish_hiding(&client, ids, closed);
        Ok(true)
    }

    fn finish_hiding(&mut self, client: &Client, ids: &[ResourceId], closed: Closed) {
        if !client.with_control(|control| closed.admit(&self.connection, control).is_ok()) {
            return;
        }
        let focus = self.shown_resource().filter(|s| ids.contains(s)).cloned();
        let shown = focus.is_some();
        let next = shown.then(|| self.after_hidden_tab(ids)).flatten();
        let tabs = &mut self.connection.tabs;
        tabs.recent.retain(|id| !ids.contains(id));
        if let Some(focus) = focus {
            // Pane focus can change without a layout pass updating tabs.focus.
            tabs.focus.insert(closed.group.id, focus);
        }
        tabs.closed.push(closed);
        if shown {
            self.close_shown(client, ids);
            if let Some(next) = next {
                self.want_automatic(next);
            }
        }
        self.refresh_layout(client);
    }

    fn after_hidden_tab(&self, ids: &[ResourceId]) -> Option<ResourceId> {
        let dismissed = self
            .connection
            .resources
            .entries
            .iter()
            .filter(|(_, mirror)| {
                self.connection
                    .resources
                    .dismissed
                    .contains(&mirror.record.key)
            })
            .map(|(id, _)| id.clone());
        let mut excluded = ids.to_vec();
        excluded.extend(dismissed);
        self.after_closing(&excluded)
            .filter(|id| !self.recently_closed(id))
            .or_else(|| {
                self.connection
                    .tabs
                    .list
                    .iter()
                    .flat_map(|tab| &tab.resources)
                    .find(|id| {
                        !excluded.contains(id)
                            && !self.recently_closed(id)
                            && self.lists_resource(id)
                    })
                    .cloned()
            })
    }

    /// Cmd+Shift+T restores a group only while every original leaf is proven.
    pub fn reopen_closed_tab(&mut self) {
        let Some(client) = self.connection.client.clone() else {
            self.connection.tabs.closed.clear();
            return;
        };
        while let Some(mut closed) = self.connection.tabs.closed.pop() {
            let restored = client.with_control(|control| {
                if !closed.reopenable(&self.connection, control) {
                    return None;
                }
                let alive = closed.alive(control);
                let focus = self.reopening_focus(&closed.group, &alive)?;
                let (_, _, mut doc, _) = control
                    .organization()
                    .arrangement_document(&closed.session)?;
                let group = closed.restoration_group();
                // The hide may still be awaiting its journal receipt. Never
                // insert a second group with the same durable identity.
                doc.groups.retain(|group| group.id != closed.group.id);
                let at = closed.index.min(doc.groups.len());
                doc.groups.insert(at, group);
                doc.active = at;
                Some(
                    control
                        .replace_arrangement(closed.session, &doc)
                        .map(|operation| (operation, focus)),
                )
            });
            match restored {
                None => {}
                Some(Err(error)) => {
                    // The failed write did not authorize a new kill. Retain
                    // the original deadline and authority for expiry/retry.
                    self.connection.tabs.closed.push(closed);
                    return self.say(NoticeKind::Error, format!("Tab not reopened: {error}"));
                }
                Some(Ok((operation, focus))) => {
                    self.connection.layout_ops.insert(operation);
                    self.restore_closed_view(&client, &mut closed, &focus);
                    self.refresh_layout(&client);
                    return;
                }
            }
        }
        self.say(NoticeKind::Info, "No recently closed tab to reopen.");
    }

    fn reopening_focus(&self, group: &Group, alive: &[ResourceId]) -> Option<ResourceId> {
        self.connection
            .tabs
            .focus
            .get(&group.id)
            .filter(|id| alive.contains(id))
            .or_else(|| alive.first())
            .cloned()
    }

    fn restore_closed_view(&mut self, client: &Client, closed: &mut Closed, focus: &ResourceId) {
        if !client.with_control(|control| {
            closed.current(&self.connection, control) && closed.leaf_alive(control, focus)
        }) {
            return;
        }
        // Reuse the source captured on close, not show()/want()'s fresh
        // publication lookup. A replacement between locks cannot be attached.
        self.drop_dead_views(client);
        self.connection.view_intents.extend(closed.sources.drain());
        if let Some(phone) = &mut self.phone {
            phone.return_to = None;
        }
        self.link.creating = None;
        self.link.created = None;
        self.link.uncertain_session = None;
        self.connection.pending_session = None;
        self.connection.pending_session_origin = None;
        self.connection.resources.returning = None;
        self.connection.view_choice += 1;
        self.connection.opening.remove(&Some(focus.clone()));
        self.connection.zoomed = None;
        self.want_automatic(focus.clone());
        if let Some(intent) = self.connection.view_intents.get(focus) {
            intent.select_session(client, &closed.session);
        }
        self.open_wanted(client);
    }

    pub(in crate::desk) fn expire_closed_tabs(&mut self, tx: &mut Tx) {
        let Some(client) = self.connection.client.clone() else {
            self.connection.tabs.closed.clear();
            return;
        };
        let mut closed = std::mem::take(&mut self.connection.tabs.closed);
        client.with_control(|control| {
            closed.retain(|closed| {
                closed.current(&self.connection, control) && !closed.alive(control).is_empty()
            });
        });
        let now = self.clock;
        let (over, waiting): (Vec<_>, Vec<_>) = closed.into_iter().partition(|c| c.until <= now);
        self.connection.tabs.closed = waiting;
        self.close_hidden(over);
        if let Some(next) = self
            .connection
            .tabs
            .closed
            .iter()
            .map(|c| c.until)
            .reduce(f64::min)
        {
            tx.wake_after(Duration::from_secs_f64((next - now).max(0.0)));
        }
    }

    pub fn flush_closed_tabs(&mut self) {
        let all = std::mem::take(&mut self.connection.tabs.closed);
        self.close_hidden(all);
    }

    fn close_hidden(&self, closed: Vec<Closed>) {
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        for closed in closed {
            client.with_control(|control| {
                if !closed.current(&self.connection, control) {
                    return;
                }
                let ids = closed.alive(control);
                if !ids.is_empty() {
                    // close_terminals_by_record resolves activations while
                    // this same lock still pins every checked record.
                    let _ = control.close_terminals(ids);
                }
            });
        }
    }
}

fn leaves_of(group: &Group) -> Vec<ResourceId> {
    group.state.tree.iter().flat_map(leaves).collect()
}
