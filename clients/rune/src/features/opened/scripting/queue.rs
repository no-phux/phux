//! The window's side of a script's command: it waits for the server's
//! sessions, runs, and answers done or why it couldn't be done.

use super::Request;
use crate::desk::Desk;

/// How a waiting script is answered: done, or its error.
pub(super) type Reply = Box<dyn FnOnce(Result<(), String>) + Send>;

/// How long a script waits for the server's sessions, in seconds; under
/// the Apple event's own two minutes, so the script hears why.
const PATIENCE: f64 = 30.0;

/// A script's command waiting for the server's sessions. Dropped
/// unanswered, as when the window closes, it answers with an error.
pub(crate) struct Script {
    request: Request,
    reply: Option<Reply>,
    /// The clock when it was first seen waiting.
    since: Option<f64>,
}

impl Script {
    fn answer(mut self, result: Result<(), String>) {
        if let Some(reply) = self.reply.take() {
            reply(result);
        }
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
        };
        self.features.opened.scripts.push(script);
    }

    /// Run the scripts waiting once the sessions are known, and answer
    /// each; one that waited too long hears so. True when any was answered.
    pub(in crate::features::opened) fn follow_scripts(&mut self, clock: f64) -> bool {
        let scripts = std::mem::take(&mut self.features.opened.scripts);
        let answered = !scripts.is_empty();
        if self.connection.topology.is_some() {
            for script in scripts {
                let result = self.scripted(&script.request);
                script.answer(result);
            }
            return answered;
        }
        let mut late = false;
        for mut script in scripts {
            let since = *script.since.get_or_insert(clock);
            if clock - since < PATIENCE {
                self.features.opened.scripts.push(script);
            } else {
                late = true;
                script.answer(Err("phux couldn't reach its server.".to_owned()));
            }
        }
        late
    }

    /// Do what a script asked, or say why it couldn't be done.
    fn scripted(&mut self, request: &Request) -> Result<(), String> {
        if self.connection.client.is_none() {
            return Err("phux isn't connected to its server.".to_owned());
        }
        let folder = match request {
            Request::Run { folder, .. } | Request::NewSession { folder, .. } => folder.as_deref(),
            Request::Show { .. } => None,
        };
        if folder.is_some() && self.machines.current.is_some() {
            return Err(
                "That folder is on this Mac, and this window shows another machine.".to_owned(),
            );
        }
        let before = self.connection.error.take();
        match request {
            Request::Run { line, folder } => self.run_in_new_tab(line, folder.as_deref()),
            Request::NewSession { name, folder } => {
                self.session_at_folder(folder.as_deref(), name.as_deref());
            }
            Request::Show {
                session: Some(name),
            } => {
                let known = self.connection.topology.as_ref().is_some_and(|topology| {
                    topology
                        .sessions
                        .iter()
                        .any(|session| &session.name == name)
                });
                if !known {
                    self.connection.error = before;
                    return Err(format!("No session is named {name}."));
                }
                self.show_session(name);
            }
            Request::Show { session: None } => {}
        }
        // The window's error line is where creating a tab or a session
        // says it failed.
        if let Some(error) = &self.connection.error {
            return Err(error.clone());
        }
        self.connection.error = before;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What queued scripts heard, in order.
    type Heard = std::sync::Arc<std::sync::Mutex<Vec<Result<(), String>>>>;

    /// The answers queued scripts hear, gathered, and a reply maker.
    fn replies() -> (Heard, impl Fn() -> Reply) {
        let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = heard.clone();
        let reply = move || -> Reply {
            let sink = sink.clone();
            Box::new(move |result| sink.lock().unwrap().push(result))
        };
        (heard, reply)
    }

    /// A script that launched the app waits for the server's sessions,
    /// then each command is answered: done, or why it couldn't be.
    #[test]
    fn scripts_wait_for_the_sessions_then_answer() {
        use crate::test_support::server::bare_session;
        let mut desk = crate::test_support::window();
        let (heard, reply) = replies();
        desk.queue_script(
            Request::Show {
                session: Some("work".to_owned()),
            },
            reply(),
        );
        assert!(!desk.follow_scripts(0.0), "no sessions known yet");
        assert!(heard.lock().unwrap().is_empty(), "still waiting");
        assert_eq!(desk.features.opened.scripts.len(), 1);

        let sessions = vec![bare_session(1, "work")];
        desk.connection.topology = Some(crate::desk::topology(sessions, Vec::new()));
        assert!(desk.follow_scripts(1.0));
        // The test window has no server connection: the command can't be
        // done, and the script hears so rather than success.
        assert_eq!(
            *heard.lock().unwrap(),
            [Err("phux isn't connected to its server.".to_owned())]
        );
        assert!(desk.features.opened.scripts.is_empty());
        assert!(!desk.follow_scripts(2.0), "once");
    }

    /// Connected, a command is done or the script hears why not: a session
    /// that isn't there, or a tab the window couldn't create.
    #[test]
    fn a_connected_script_hears_what_failed() {
        use crate::test_support::server::bare_session;
        let mut desk = crate::test_support::window();
        desk.connection.client = Some(std::sync::Arc::new(phux_client_runtime::Runtime::embedded(
            phux_client_runtime::control::ControlOptions::default(),
        )));
        let sessions = vec![bare_session(1, "work")];
        desk.connection.topology = Some(crate::desk::topology(sessions, Vec::new()));
        let show = |name: &str| Request::Show {
            session: Some(name.to_owned()),
        };
        assert_eq!(desk.scripted(&show("work")), Ok(()));
        assert_eq!(
            desk.scripted(&show("missing")),
            Err("No session is named missing.".to_owned())
        );
        // Nothing attached: the window can't create the tab, and the
        // script hears the window's own error line.
        let run = Request::Run {
            line: "make".to_owned(),
            folder: None,
        };
        assert_eq!(
            desk.scripted(&run),
            Err("Terminal creation was not queued: session_unavailable".to_owned())
        );
        // A folder here, while the window shows another machine.
        desk.machines.current = Some("other".to_owned());
        let at = Request::NewSession {
            name: None,
            folder: Some(std::env::temp_dir()),
        };
        assert!(desk.scripted(&at).unwrap_err().contains("another machine"));
    }

    #[test]
    fn a_script_that_waits_too_long_hears_why() {
        let mut desk = crate::test_support::window();
        let (heard, reply) = replies();
        desk.queue_script(Request::Show { session: None }, reply());
        assert!(!desk.follow_scripts(100.0));
        assert!(!desk.follow_scripts(100.0 + PATIENCE - 1.0));
        assert!(heard.lock().unwrap().is_empty());
        assert!(desk.follow_scripts(100.0 + PATIENCE));
        assert_eq!(
            *heard.lock().unwrap(),
            [Err("phux couldn't reach its server.".to_owned())]
        );
        desk.queue_script(Request::Show { session: None }, reply());
        drop(desk);
        assert_eq!(
            heard.lock().unwrap().last(),
            Some(&Err("phux closed before it could do that.".to_owned())),
            "a window closing answers what waits"
        );
    }
}
