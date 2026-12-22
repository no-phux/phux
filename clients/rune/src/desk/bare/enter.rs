//! Into the bare window: the session is made at the grid its pane will
//! have, and the window follows its create to the pane.

use phux_protocol::ids::{OperationId, SessionKey};

use super::{Bare, Origin, State, command, unused_name};
use crate::desk::{Desk, NoticeKind};
use crate::grid::Metrics;

/// The cells of the chrome-less window's one pane: `window` less the `band`
/// and the pane's own `pad`, as the pane's layout measures it
/// (`ui::panes::measured_grid`). None before the window has a size.
pub(super) fn grid(metrics: &Metrics, window: [f32; 2], band: f32, pad: f32) -> Option<(u16, u16)> {
    let area = [window[0] - 2.0 * pad, window[1] - band - 2.0 * pad];
    (area[0] >= 1.0 && area[1] >= 1.0).then(|| metrics.fit(area))
}

impl Desk {
    /// The grid the terminal UI's pane gets once the window shows it alone:
    /// what its session is created at, so the nested terminal UI lays the
    /// origin's panes out once, for the real window.
    pub(crate) fn bare_grid(&self) -> Option<(u16, u16)> {
        let window = [self.window_w, self.window_h];
        let band = self.features.scenes.bare.band.get();
        grid(&self.metrics(), window, band, crate::ui::PAD)
    }

    /// Whether the terminal UI can be entered now, saying why not when the
    /// window has a connection and nothing to attach. Never while a switch
    /// to another session is on its way: the origin would be the session
    /// on screen and the connection's selection the one coming, which reads
    /// as the person having left.
    pub(super) fn can_enter_bare(&mut self) -> bool {
        let Some(client) = self
            .connection
            .client
            .as_ref()
            .filter(|_| self.phone.is_none())
        else {
            return false;
        };
        let switching = self.displayed_session() != client.selected_session();
        if self.bare_origin().is_none() {
            self.say(NoticeKind::Info, "Open a session first.");
            return false;
        }
        !switching
    }

    /// The session on screen and the pane shown in it, to come back to.
    fn bare_origin(&self) -> Option<Origin> {
        let client = self.connection.client.as_ref()?;
        let session = self.selected_entry(client)?;
        Some(Origin {
            name: session.name.clone(),
            key: session.key,
            pane: self.shown_layout_owner().cloned(),
        })
    }

    pub(super) fn enter_bare(&mut self) {
        if !self.can_enter_bare() {
            return;
        }
        let Some(origin) = self.bare_origin() else {
            return;
        };
        let session = unused_name(self.connection.topology.as_ref(), "tui");
        // Rune's CLI is only this computer's.
        let local = self.machines.current.is_none();
        let phux = self.launch.phux.as_ref().filter(|_| local);
        let phux = phux.and_then(|path| path.to_str());
        let argv = command(phux, &origin.name);
        let size = self.bare_grid();
        let Some(operation) = self.create_bare_session(session.clone(), argv, size) else {
            return;
        };
        // On record before its answer: one that never comes still names it.
        self.note_bare_create(&session, operation);
        self.bare = Some(Bare {
            session,
            key: None,
            origin,
            state: State::Creating,
            since: self.clock,
            operation: Some(operation),
            epoch: self.connection.view_epoch,
            pane: None,
        });
    }

    /// The bare session's create committed as `key`: the window now waits
    /// for its pane. A commit that names no session has nothing to follow
    /// or to end.
    pub(in crate::desk) fn bare_created(
        &mut self,
        operation: OperationId,
        key: Option<SessionKey>,
    ) {
        let clock = self.clock;
        if !(self.bare.as_ref()).is_some_and(|bare| bare.awaits(operation)) {
            return;
        }
        self.forget_bare_create(operation);
        let (Some(key), Some(bare)) = (key, self.bare.as_mut()) else {
            return self.retire_bare();
        };
        bare.key = Some(key);
        bare.state = State::Landing { listed: false };
        bare.since = clock;
        self.claim_bare(key);
    }

    /// The bare session's create was refused or lost: nothing was made that
    /// this window can name. One whose outcome is `unknown` may still have
    /// made a session: it is ended if its answer comes after all, and
    /// looked for by name once it can no longer be answered.
    pub(in crate::desk) fn bare_create_failed(&mut self, operation: OperationId, unknown: bool) {
        if !(self.bare.as_ref()).is_some_and(|bare| bare.awaits(operation)) {
            return;
        }
        if unknown {
            self.features.scenes.bare.doom(operation);
            self.bare_create_unanswered();
        } else {
            self.forget_bare_create(operation);
        }
        self.retire_bare();
    }

    /// The window stopped following its creates (the connection changed): a
    /// session still being made is ended when its create answers, and one
    /// made and not yet shown is ended now.
    pub(in crate::desk) fn bare_creation_dropped(&mut self) {
        let state = self.bare.as_ref().map(|bare| bare.state);
        if matches!(state, Some(State::Creating | State::Landing { .. })) {
            self.end_bare(super::leave::Exit::Now);
        }
    }

    /// A create the window had stopped waiting for answered: its session is
    /// ended by key, and nothing selects it. True when `operation` was one.
    pub(in crate::desk) fn bare_left_create(
        &mut self,
        operation: OperationId,
        outcome: &phux_client_core::org_ops::OrgOutcome,
    ) -> bool {
        use phux_client_core::org_ops::OrgOutcome;
        if !self.features.scenes.bare.take_doomed(operation) {
            return false;
        }
        if self.link.creating == Some(operation) {
            self.link.creating = None;
        }
        if matches!(outcome, OrgOutcome::Unknown { .. }) {
            // Still unanswered: its record stands.
            self.features.scenes.bare.doom(operation);
            return true;
        }
        self.forget_bare_create(operation);
        if let OrgOutcome::Committed(receipt) = outcome
            && let Some(key) = receipt.session
        {
            // On record first: a kill that cannot be sent is tried again
            // the next time the app connects.
            self.claim_bare(key);
            self.kill_bare_session(key, true);
            super::reap::release(key);
        }
        true
    }
}

impl Bare {
    /// Whether this round trip still waits on `operation`'s answer.
    fn awaits(&self, operation: OperationId) -> bool {
        self.state == State::Creating && self.operation == Some(operation)
    }
}
