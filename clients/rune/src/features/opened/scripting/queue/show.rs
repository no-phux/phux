//! A script's `show`: binding the exact live target, waiting for its pane or
//! session to reach the painted layout, and finishing without replay.

use std::sync::{Arc, Weak};
use std::time::Instant;

use phux_client_runtime::Client;
use phux_protocol::ids::{ResourceId, SessionKey};

use super::{Ran, Script};
use crate::desk::Desk;

/// A session a script asked to show.
#[derive(Debug)]
pub(super) struct Showing {
    pub(super) name: String,
    pub(super) session_id: u32,
    /// When reported; `None` proves nothing.
    pub(super) session_key: Option<SessionKey>,
    pub(super) client: Weak<Client>,
    pub(super) machine: Option<String>,
    pub(super) server_label: Option<String>,
    pub(super) server_id: Option<Vec<u8>>,
    pub(super) epoch: u64,
    pub(super) state: ShowingState,
}

#[derive(Debug)]
pub(super) enum ShowingState {
    Session,
    /// Its pane on the way to the screen, and when it was asked for.
    Pane {
        resource: ResourceId,
        since: Instant,
    },
}

enum Follow {
    Kept,
    Done,
    Cancelled(String),
}

impl Desk {
    /// Ask the window to show the session with `id`, or named `name`, bound to the exact client, server
    /// incarnation and live session asked of. Nothing is mutated unless the
    /// live connection is the one the listed topology was observed on.
    pub(super) fn begin_show(&mut self, name: &str, id: Option<&str>) -> Result<Ran, String> {
        let topology = self.connection.topology.as_ref();
        let session = topology.and_then(|topology| match id {
            Some(id) => topology.session(id.parse().ok()?),
            None => topology.session_named(name),
        });
        let Some(session) = session.cloned() else {
            return Err(match id {
                Some(_) => format!("Session {name} is no longer open."),
                None => format!("No session is named {name}."),
            });
        };
        let name = session.name.as_str();
        let Some((epoch, server_id)) = self.qualified_view_identity() else {
            return Err(format!("phux couldn't show session {name}."));
        };
        let (session_id, session_key) = (session.id, session.key);
        let client = self.connection.client.clone();
        self.show_session(name);
        if let Some(error) = &self.connection.error {
            return Err(error.clone());
        }
        let mut showing = Showing {
            name: name.to_owned(),
            session_id,
            session_key,
            client: client.as_ref().map_or_else(Weak::new, Arc::downgrade),
            machine: self.machines.current.clone(),
            server_label: self.connection.server.clone(),
            server_id,
            epoch,
            state: ShowingState::Session,
        };
        if self.showing_namespace_matches(&showing)
            && self.showing_target_intact(&showing)
            && self.shows_target(&showing)
        {
            return Ok(Ran::Done(None));
        }
        if let Some((resource, since)) = self.pending_pane_for(session_id) {
            showing.state = ShowingState::Pane { resource, since };
            return Ok(Ran::Showing(showing));
        }
        if self.attached_on(session_id) {
            return Ok(Ran::Showing(showing));
        }
        Err(format!("phux couldn't show session {name}."))
    }

    /// The pane on its way to `session_id`, and when it was asked for.
    fn pending_pane_for(&self, session_id: u32) -> Option<(ResourceId, Instant)> {
        let (session, resource) = self.pending_switch()?;
        if session != session_id {
            return None;
        }
        let (wanted, since) = self.connection.wanted.as_ref()?;
        (wanted == &resource).then_some((resource, *since))
    }

    /// Whether the window has attached `session_id` with no pane pending.
    fn attached_on(&self, session_id: u32) -> bool {
        self.connection.wanted.is_none()
            && self.connection.client.as_ref().is_some_and(|client| {
                client.selected_session() == Some(session_id) && self.view_is_qualified()
            })
    }

    /// Whether `showing` was asked of this exact qualified client, server
    /// incarnation and host; a replacement never matches by name.
    pub(super) fn showing_namespace_matches(&self, showing: &Showing) -> bool {
        if self.machines.current != showing.machine
            || self.connection.server != showing.server_label
        {
            return false;
        }
        let Some(client) = self.connection.client.as_ref() else {
            return false;
        };
        if !Weak::ptr_eq(&Arc::downgrade(client), &showing.client) {
            return false;
        }
        self.qualified_view_identity()
            .is_some_and(|(epoch, server_id)| {
                epoch == showing.epoch && server_id == showing.server_id
            })
    }

    /// Whether the live session `showing` asked for is still the same one:
    /// its reported key (when any) and name. A reused live id is only told
    /// apart by a changed key or a new connection incarnation.
    pub(super) fn showing_target_intact(&self, showing: &Showing) -> bool {
        self.connection
            .topology
            .as_ref()
            .and_then(|topology| topology.session(showing.session_id))
            .is_some_and(|session| {
                let same_key = session.key == showing.session_key;
                let same_name = session.name == showing.name;
                same_key && same_name
            })
    }

    /// Whether the window already shows `showing`'s session in the layout
    /// it actually paints.
    fn shows_target(&self, showing: &Showing) -> bool {
        if self.displayed_session() != Some(showing.session_id)
            || self.selected_session_name().as_deref() != Some(showing.name.as_str())
            || self.pending_switch().is_some()
            || self.layout_is_stale()
        {
            return false;
        }
        match &showing.state {
            ShowingState::Pane { resource, .. } => self.shown_resource() == Some(resource),
            ShowingState::Session => true,
        }
    }

    /// Follow a pending show; true while it is kept waiting.
    pub(super) fn follow_showing(
        &mut self,
        script: &mut Script,
        showing: &mut Showing,
        clock: f64,
    ) -> bool {
        match self.showing_outcome(showing) {
            Follow::Kept => {
                if script.late(clock) {
                    let why = format!(
                        "phux asked to show session {}, but it never appeared.",
                        showing.name
                    );
                    self.finish_script(script, Err(why));
                    return false;
                }
                true
            }
            Follow::Done => {
                self.finish_script(script, Ok(None));
                false
            }
            Follow::Cancelled(why) => {
                self.finish_script(script, Err(why));
                false
            }
        }
    }

    /// Where a pending show stands: done, kept, or cancelled because the
    /// exact thing it asked for is gone.
    fn showing_outcome(&self, showing: &mut Showing) -> Follow {
        if !self.showing_namespace_matches(showing) {
            return Follow::Cancelled(format!(
                "phux switched away before it could show session {}.",
                showing.name
            ));
        }
        if !self.showing_target_intact(showing) {
            return Follow::Cancelled(format!(
                "Session {} changed before phux could show it.",
                showing.name
            ));
        }
        if self.shows_target(showing) {
            return Follow::Done;
        }
        self.follow_pending(showing)
    }

    /// Follow the switch a pending show asked for, recording its pane when
    /// the window picks one.
    fn follow_pending(&self, showing: &mut Showing) -> Follow {
        let wanted = self.connection.wanted.clone();
        if let ShowingState::Pane { resource, since } = &showing.state {
            if self.switch_failed_for(resource) || self.opening_stalled(Some(resource)) {
                return Follow::Cancelled(format!("phux couldn't show session {}.", showing.name));
            }
            if wanted.as_ref() != Some(&(resource.clone(), *since)) {
                return Follow::Cancelled(Self::show_cancelled(showing));
            }
            return Follow::Kept;
        }
        if let Some((session, resource)) = self.pending_switch() {
            if session != showing.session_id {
                return Follow::Cancelled(Self::show_cancelled(showing));
            }
            let Some((wanted, since)) = wanted else {
                return Follow::Cancelled(Self::show_cancelled(showing));
            };
            if wanted != resource {
                return Follow::Cancelled(Self::show_cancelled(showing));
            }
            showing.state = ShowingState::Pane { resource, since };
            return Follow::Kept;
        }
        if self
            .connection
            .client
            .as_ref()
            .and_then(|client| client.selected_session())
            != Some(showing.session_id)
        {
            return Follow::Cancelled(Self::show_cancelled(showing));
        }
        Follow::Kept
    }

    /// A pending show that stopped being what the person was going to.
    fn show_cancelled(showing: &Showing) -> String {
        format!("Showing session {} was cancelled.", showing.name)
    }
}
