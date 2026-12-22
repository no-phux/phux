//! The window's side of a script's command: it waits for the server's
//! sessions, runs, and answers with its result or why it couldn't be done.
//! A new session is answered once the server lists it, so the script can
//! use the session it gets back straight away.

use std::time::Duration;

use phux_client_runtime::control::Status;
use rune::Tx;

use super::{Request, Session, View};
use crate::desk::Desk;
use crate::palette::Target;

mod show;

use show::Showing;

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

    /// Ask the idle window to poll again when this wait's budget expires.
    fn arm_deadline(&mut self, clock: f64, tx: &mut Tx) {
        let since = *self.since.get_or_insert(clock);
        let left = (PATIENCE - (clock - since)).max(0.0);
        tx.wake_after(Duration::from_secs_f64(left));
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
                script.arm_deadline(clock, tx);
                self.features.opened.scripts.push(script);
            } else {
                answered = true;
            }
        }
        answered
    }

    /// Cancel a pending show whose exact window/client/server no longer
    /// matches, before a poll can early-return without a client. Other waits
    /// (creation, topology) keep their existing semantics.
    pub(in crate::features::opened) fn retire_showing_scripts(&mut self) -> bool {
        let scripts = std::mem::take(&mut self.features.opened.scripts);
        let mut answered = false;
        for mut script in scripts {
            let stale = script
                .showing
                .as_ref()
                .is_some_and(|showing| !self.showing_namespace_matches(showing));
            if !stale {
                self.features.opened.scripts.push(script);
                continue;
            }
            let name = script
                .showing
                .as_ref()
                .map_or_default(|showing| showing.name.clone());
            let why = format!("phux switched away before it could show session {name}.");
            self.finish_script(&mut script, Err(why));
            answered = true;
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
            Request::Show { session: Some(_) } | Request::ShowSession { .. } => {
                self.connection.client.is_none() || self.view_is_qualified()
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
                // `features::poll` runs after `open_wanted`, `refresh_layout`
                // and `tend_opening`; one immediate wake lets the transition
                // settle without making every idle poll busy.
                tx.wake_after(Duration::ZERO);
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

    /// Do what a script asked, or say why it couldn't be done.
    fn scripted(&mut self, request: &Request, tx: &mut Tx) -> Result<Ran, String> {
        if self.connection.client.is_none() {
            return Err("phux isn't connected to its server.".to_owned());
        }
        let folder = match request {
            Request::Run { folder, .. } | Request::NewSession { folder, .. } => folder.as_deref(),
            Request::Show { .. } | Request::ShowSession { .. } | Request::Perform(_) => None,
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
            }
            | Request::ShowSession { name, .. } => match self.begin_show(name, request.id()) {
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
#[path = "queue_show_fixture_tests.rs"]
mod show_fixture;

#[cfg(test)]
#[path = "queue_show_tests.rs"]
mod show_tests;

#[cfg(test)]
#[path = "queue_show_fence_tests.rs"]
mod show_fence_tests;
