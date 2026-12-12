//! The window's side of a script's command: it waits for the server's
//! sessions, runs, and answers with its result or why it couldn't be done.
//! A new session is answered once the server lists it, so the script can
//! use the session it gets back straight away.

use std::sync::{Arc, Weak};
use std::time::Instant;

use phux_client_runtime::Client;
use phux_client_runtime::control::Status;
use phux_protocol::ids::{ResourceId, SessionKey};
use rune::Tx;

use super::{Request, Session, View};
use crate::desk::Desk;
use crate::palette::Target;

/// How a script's command went: its result (a session, or nothing), or
/// the script's error.
pub(super) type Answer = Result<Option<Session>, String>;

/// How a waiting script is answered.
pub(crate) type Reply = Box<dyn FnOnce(Answer) + Send>;

/// How long a script waits for the server's sessions, or for the session it
/// created to be listed, in seconds; under the Apple event's own two
/// minutes, so the script hears why.
const PATIENCE: f64 = 30.0;

/// A script's command waiting for the server's sessions. Dropped
/// unanswered, as when the window closes, it answers with an error.
pub(crate) struct Script {
    request: Request,
    reply: Option<Reply>,
    /// The clock when it was first seen waiting, or when its session was
    /// asked for.
    since: Option<f64>,
    /// The session it asked the server for, until the server lists it.
    creating: Option<String>,
    /// The session it asked to show, until that session's pane lands.
    showing: Option<Showing>,
}

/// A session a script asked to show.
#[derive(Debug)]
struct Showing {
    name: String,
    session_id: u32,
    /// When reported; `None` proves nothing.
    session_key: Option<SessionKey>,
    client: Weak<Client>,
    machine: Option<String>,
    server_label: Option<String>,
    server_id: Option<Vec<u8>>,
    epoch: u64,
    state: ShowingState,
}

#[derive(Debug)]
enum ShowingState {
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

/// What running a script's command did.
#[derive(Debug)]
enum Ran {
    Done(Option<Session>),
    Creating(String),
    Showing(Showing),
}

impl Script {
    fn answer(&mut self, answer: Answer) {
        if let Some(reply) = self.reply.take() {
            reply(answer);
        }
    }

    /// Whether it has waited `PATIENCE` by `clock`, counting from now when
    /// it hadn't started.
    fn late(&mut self, clock: f64) -> bool {
        clock - *self.since.get_or_insert(clock) >= PATIENCE
    }
}

impl Drop for Script {
    fn drop(&mut self) {
        if let Some(reply) = self.reply.take() {
            reply(Err("phux closed before it could do that.".to_owned()));
        }
    }
}

impl std::fmt::Debug for Script {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Script")
            .field("request", &self.request)
            .field("since", &self.since)
            .field("creating", &self.creating)
            .field("showing", &self.showing)
            .finish_non_exhaustive()
    }
}

impl Desk {
    /// Run `request` once the server's sessions are known; `reply` hears
    /// how it went.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(super) fn queue_script(&mut self, request: Request, reply: Reply) {
        let script = Script {
            request,
            reply: Some(reply),
            since: None,
            creating: None,
            showing: None,
        };
        self.features.opened.scripts.push(script);
    }

    /// Run the scripts waiting once the sessions are known, and answer
    /// each; one that waited too long hears so. True when any was answered.
    pub(in crate::features::opened) fn follow_scripts(&mut self, clock: f64, tx: &mut Tx) -> bool {
        let scripts = std::mem::take(&mut self.features.opened.scripts);
        let mut answered = false;
        for mut script in scripts {
            if self.step_script(&mut script, clock, tx) {
                self.features.opened.scripts.push(script);
            } else {
                answered = true;
            }
        }
        answered
    }

    /// Poll one waiting script; true while it is kept waiting.
    fn step_script(&mut self, script: &mut Script, clock: f64, tx: &mut Tx) -> bool {
        if let Some(mut showing) = script.showing.take() {
            if self.follow_showing(script, &mut showing, clock) {
                script.showing = Some(showing);
                return true;
            }
            return false;
        }
        if let Some(name) = script.creating.clone() {
            return self.follow_created(script, &name, clock);
        }
        if self.connection.topology.is_some()
            && (self.ready_for(&script.request) || script.late(clock))
        {
            return self.run_script(script, clock, tx);
        }
        if script.late(clock) {
            self.finish_script(script, Err("phux couldn't reach its server.".to_owned()));
            return false;
        }
        true
    }

    /// Answer `script`, publishing what the window lists first so its reply
    /// already reads the result it asked for.
    fn finish_script(&mut self, script: &mut Script, answer: Answer) {
        self.sync_script_view();
        script.answer(answer);
    }

    /// Whether the window can do `request` now: a new tab or a show needs
    /// its session attached first.
    fn ready_for(&self, request: &Request) -> bool {
        match request {
            Request::Run { .. } => self.connection.client.as_ref().is_none_or(|client| {
                client.with_control(|control| {
                    control.status() == Status::Attached
                        && control
                            .attached_session()
                            .or_else(|| control.selected_session())
                            .is_some()
                })
            }),
            Request::Show { session: Some(_) } => {
                self.connection.client.as_ref().is_none_or(|client| {
                    client.with_control(|control| control.status() == Status::Attached)
                })
            }
            _ => true,
        }
    }

    /// Run `script`; true while it is kept waiting.
    fn run_script(&mut self, script: &mut Script, clock: f64, tx: &mut Tx) -> bool {
        match self.scripted(&script.request, tx) {
            Ok(Ran::Creating(name)) => {
                script.creating = Some(name);
                script.since = Some(clock);
                true
            }
            Ok(Ran::Showing(showing)) => {
                script.showing = Some(showing);
                // The first wait may already have started its budget: never
                // reset it, or a switch that never lands could wait forever.
                let _ = script.since.get_or_insert(clock);
                true
            }
            Ok(Ran::Done(session)) => {
                self.finish_script(script, Ok(session));
                false
            }
            Err(why) => {
                self.finish_script(script, Err(why));
                false
            }
        }
    }

    /// A created session's script: answered with the session once the
    /// server lists it; true while it is kept waiting.
    fn follow_created(&mut self, script: &mut Script, name: &str, clock: f64) -> bool {
        if let Some(session) = self.script_session(name) {
            self.finish_script(script, Ok(Some(session)));
            return false;
        }
        if script.late(clock) {
            let why = format!("phux asked for session {name}, but its server never listed it.");
            self.finish_script(script, Err(why));
            return false;
        }
        true
    }

    /// Ask the window to show `name`, bound to the exact client, server
    /// incarnation and live session asked of.
    fn begin_show(&mut self, name: &str) -> Result<Ran, String> {
        let session = self
            .connection
            .topology
            .as_ref()
            .and_then(|topology| topology.session_named(name))
            .cloned();
        let Some(session) = session else {
            return Err(format!("No session is named {name}."));
        };
        let (session_id, session_key) = (session.id, session.key);
        let client = self.connection.client.clone();
        let (status, epoch, server_id) =
            client.as_ref().map_or((Status::Idle, 0, None), |client| {
                client.with_control(|control| {
                    (
                        control.status(),
                        control.connection_epoch(),
                        control.server().map(|server| server.id.clone()),
                    )
                })
            });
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
        if status == Status::Attached && self.attached_on(session_id) {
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
                client.selected_session() == Some(session_id)
                    && client.with_control(|control| control.status() == Status::Attached)
            })
    }

    /// Whether `showing` was asked of this exact client, server incarnation
    /// and host; a replacement never matches by name.
    fn showing_namespace_matches(&self, showing: &Showing) -> bool {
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
        client.with_control(|control| {
            control.status() == Status::Attached
                && control.connection_epoch() == showing.epoch
                && control.server().map(|server| server.id.as_slice())
                    == showing.server_id.as_deref()
        })
    }

    /// Whether the live session `showing` asked for is still the same one:
    /// its reported key (when any) and name. A reused live id is only told
    /// apart by a changed key or a new connection incarnation.
    fn showing_target_intact(&self, showing: &Showing) -> bool {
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

    /// Whether the window already shows `showing`'s session.
    fn shows_target(&self, showing: &Showing) -> bool {
        if self.displayed_session() != Some(showing.session_id)
            || self.selected_session_name().as_deref() != Some(showing.name.as_str())
            || self.pending_switch().is_some()
        {
            return false;
        }
        match &showing.state {
            ShowingState::Pane { resource, .. } => self.shown_resource() == Some(resource),
            ShowingState::Session => true,
        }
    }

    /// Follow a pending show; true while it is kept waiting.
    fn follow_showing(&mut self, script: &mut Script, showing: &mut Showing, clock: f64) -> bool {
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
            if self.switch_failed_for(resource) {
                return Follow::Cancelled(format!("phux couldn't show session {}.", showing.name));
            }
            if wanted.as_ref() != Some(&(resource.clone(), *since)) {
                return Follow::Cancelled(format!(
                    "Showing session {} was cancelled.",
                    showing.name
                ));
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

    /// Do what a script asked, or say why it couldn't be done.
    fn scripted(&mut self, request: &Request, tx: &mut Tx) -> Result<Ran, String> {
        if self.connection.client.is_none() {
            return Err("phux isn't connected to its server.".to_owned());
        }
        let folder = match request {
            Request::Run { folder, .. } | Request::NewSession { folder, .. } => folder.as_deref(),
            Request::Show { .. } | Request::Perform(_) => None,
        };
        if folder.is_some() && self.machines.current.is_some() {
            return Err(
                "That folder is on this Mac, and this window shows another host.".to_owned(),
            );
        }
        self.run_request(request, tx)
    }

    /// Run a request, keeping the window's error line.
    fn run_request(&mut self, request: &Request, tx: &mut Tx) -> Result<Ran, String> {
        let before = self.connection.error.take();
        let ran = match request {
            Request::Run { line, folder } => {
                let session = self.selected_session_name();
                self.run_in_new_tab(line, folder.as_deref());
                Ran::Done(session.and_then(|name| self.script_session(&name)))
            }
            Request::NewSession { name, folder } => {
                let asked = self.session_at_folder(folder.as_deref(), name.as_deref());
                asked.map_or(Ran::Done(None), Ran::Creating)
            }
            Request::Show {
                session: Some(name),
            } => match self.begin_show(name) {
                Ok(ran) => ran,
                Err(why) => {
                    // A missing session restores the error line; a failed
                    // show keeps the error the window set.
                    if self.connection.error.is_none() {
                        self.connection.error = before;
                    }
                    return Err(why);
                }
            },
            Request::Show { session: None } => Ran::Done(None),
            Request::Perform(action) => {
                self.menu_command(*action, tx);
                Ran::Done(None)
            }
        };
        // The window's error line is where creating a tab or a session
        // says it failed.
        if let Some(error) = &self.connection.error {
            return Err(error.clone());
        }
        self.connection.error = before;
        Ok(ran)
    }

    /// The listed session named `name`, as a script sees it.
    fn script_session(&self, name: &str) -> Option<Session> {
        let topology = self.connection.topology.as_ref()?;
        let session = topology.session_named(name)?;
        Some(Session {
            id: session.id.to_string(),
            name: session.name.clone(),
        })
    }

    /// What scripts read: the sessions as the palette lists them, and the
    /// one on screen.
    pub(in crate::features::opened) fn script_view(&self) -> View {
        let topology = self.connection.topology.as_ref();
        let order = self.connection.reorder.order();
        let sessions = crate::palette::session_items(topology, order)
            .into_iter()
            .filter_map(|item| match item.target {
                Target::Session(name) => self.script_session(&name),
                _ => None,
            })
            .collect();
        View {
            sessions,
            current: self.selected_session_name(),
        }
    }
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "queue_show_tests.rs"]
mod show_tests;
