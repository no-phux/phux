//! Out of the bare window. Every way out comes through [`Desk::end_bare`],
//! which ends the session this window made, by key.

use phux_client_runtime::Client;
use phux_protocol::ids::SessionKey;

use super::State;
use crate::desk::{Desk, NoticeKind};

/// Where the window goes once the session is ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::desk) enum Exit {
    /// Back to the session and pane it came from.
    Home,
    /// Nowhere: the person has already gone somewhere else.
    Stay,
    /// Nowhere, and nothing is waited for: the window is closing, or its
    /// connection is gone.
    Now,
}

/// How long a window back from its terminal UI takes its panes' sizes
/// from a sizer on record: as long as the scene may cover the return.
const TAKES_FOR: f64 = 2.0;

impl Desk {
    /// The person asked to leave. While the session is ending it is asked
    /// for already. A window whose connection is down cannot see the
    /// session end, so it waits for nothing: its chrome comes back at
    /// once, and the session is ended when the connection is back (`reap`).
    pub(super) fn leave_bare(&mut self) {
        let attached = self.connection.client.is_some()
            && self.connection.status == phux_client_runtime::control::Status::Attached;
        self.end_bare(if attached { Exit::Home } else { Exit::Now });
    }

    /// End the bare window's session and take the window out of it: the one
    /// way out, whichever way the person left (the chord, another session,
    /// a link, the terminal UI's own detach, a closed window, a lost
    /// connection). A session with no key yet is ended when its create
    /// answers. A second call while it is ending does nothing more, except
    /// that `Exit::Now` stops waiting for it.
    pub(in crate::desk) fn end_bare(&mut self, exit: Exit) {
        let Some(bare) = self.bare.as_ref() else {
            return;
        };
        let (state, key, operation) = (bare.state, bare.key, bare.operation);
        if matches!(state, State::Leaving { .. }) {
            if exit == Exit::Now {
                self.retire_bare();
            }
            return;
        }
        self.drop_bare_selection();
        let Some(key) = key else {
            if let Some(operation) = operation.filter(|_| state == State::Creating) {
                self.features.scenes.bare.doom(operation);
                // Its answer may never reach this window.
                self.bare_create_unanswered();
            }
            return self.retire_bare();
        };
        // One that was shown and is no longer listed ended itself.
        if state != State::Shown || self.bare_session_id().is_some() {
            // Waiting for nothing, the window has no connection to speak
            // of: a kill that cannot be sent is `reap`'s, not an error.
            self.kill_bare_session(key, exit != Exit::Now);
        }
        if exit == Exit::Now {
            return self.retire_bare();
        }
        let clock = self.clock;
        if let Some(bare) = &mut self.bare {
            bare.state = State::Leaving {
                chromeless: state == State::Shown,
                home: exit == Exit::Home,
            };
            bare.since = clock;
        }
    }

    /// Ask the host to end session `key`. False when it could not be
    /// asked, and said when `aloud`; `reap` asks again on the next
    /// connection.
    pub(super) fn kill_bare_session(&mut self, key: SessionKey, aloud: bool) -> bool {
        let Some(client) = self.connection.client.clone() else {
            return false;
        };
        let asked = client.with_control(|control| control.kill_session(key));
        if let (Err(error), true) = (&asked, aloud) {
            self.say(NoticeKind::Error, format!("Session not closed: {error}"));
        }
        asked.is_ok()
    }

    /// Stop the window following the bare session's create to its pane.
    fn drop_bare_selection(&mut self) {
        let Some(bare) = &self.bare else { return };
        if bare.operation.is_some() && self.link.creating == bare.operation {
            self.link.creating = None;
        }
        let pending = self.connection.pending_session.as_ref() == Some(&bare.session);
        let created = bare.key.is_some() && self.link.created == bare.key;
        if created {
            self.link.created = None;
            self.link.created_target = None;
        }
        if pending || created {
            self.connection.pending_session = None;
            self.connection.pending_session_origin = None;
        }
    }

    /// The window is closing, or has no connection: end the session if it
    /// can still be asked for, and wait for nothing. True when the window
    /// was in the round trip.
    pub(crate) fn drop_bare(&mut self) -> bool {
        let was = self.bare.is_some();
        self.end_bare(Exit::Now);
        was
    }

    /// A cut reached its covered moment: make the switch it was begun for,
    /// and no other. A cut out of a terminal UI that has meanwhile ended
    /// itself must not go back in.
    pub(crate) fn cut_bare(&mut self, entering: bool) {
        if entering == self.bare.is_none() {
            self.switch_bare();
        }
    }

    /// Forget the round trip. Its session stays on record until it is seen
    /// gone, so one that outlives this is still ended (`reap`).
    pub(super) fn retire_bare(&mut self) {
        let Some(bare) = self.bare.take() else {
            return;
        };
        self.features.scenes.bare.home_at = Some(self.clock);
        if let Some(key) = bare.key {
            super::reap::release(key);
        }
    }

    /// The window as it is just back from its terminal UI.
    #[cfg(test)]
    pub(crate) const fn came_home(&mut self) {
        self.features.scenes.bare.home_at = Some(self.clock);
    }

    /// Whether the window is just back from its terminal UI. Leaving it
    /// was a use of this window, so the panes it comes back to take the
    /// sizes it fits them to, though the nested client that sized them
    /// may still be on its way out and on record as their sizer.
    pub(in crate::desk) fn bare_takes_sizes(&self) -> bool {
        let home_at = self.features.scenes.bare.home_at;
        self.bare.is_none() && home_at.is_some_and(|at| self.clock - at < TAKES_FOR)
    }

    /// Select the session the window came from, by key, and ask for the
    /// pane it was showing there. With the origin gone there is nowhere to
    /// go back to: the window's usual choice of a session takes over.
    pub(super) fn bare_go_home(&mut self, client: &Client) {
        let Some(origin) = self.bare.as_ref().map(|bare| bare.origin.clone()) else {
            return;
        };
        let Some(topology) = self.connection.topology.as_ref() else {
            return;
        };
        let Some(session) = super::settle::origin_session(topology, &origin) else {
            return self.retire_bare();
        };
        let (id, key, name) = (session.id, session.key, session.name.clone());
        let listed = |pane: &phux_protocol::ids::ResourceId| {
            crate::desk::view_intent::resource_session(topology, pane) == Some(id)
        };
        // The pane it showed; one that closed meanwhile leaves the pane the
        // window last left there, as any return to a session lands.
        let pane = (origin.pane.filter(listed)).or_else(|| self.left_in(id).cloned());
        if client.selected_session() != Some(id) {
            let _ = match key {
                Some(key) => crate::desk::view_intent::select_keyed_session(
                    client,
                    self.connection.view_server.as_deref(),
                    self.connection.view_epoch,
                    &key,
                ),
                None => self.connection.select_named_session(client, &name),
            };
        }
        let wanted = self.connection.wanted.as_ref().map(|(pane, _)| pane);
        if let Some(pane) = pane
            && self.shown_resource() != Some(&pane)
            && wanted != Some(&pane)
        {
            self.want(pane);
        }
    }
}
