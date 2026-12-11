//! One connection to an OpenCode server: opencode-kit's workers, the
//! sessions followed on it, and what its news means for the panes. Writes
//! (a prompt, Stop, a dock's answer) go on its write lane only from a pane
//! that holds the endpoint (`compose`).

use std::collections::HashSet;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

use opencode_kit::client::{self, Incoming, Request, Server, Write};
use phux_protocol::agent_endpoint::EndpointSecret;
use rune::Waker;

use super::catalog::{self, Catalog};
use super::{Stream, Target, backoff};
use crate::features::opencode::why::Why;

/// One OpenCode server, and the sessions this window follows on it.
pub(super) struct Conn {
    /// Monotonic local generation identifying this connection instance without
    /// exposing any credential.
    pub(super) generation: u64,
    /// The credential it was opened with, to tell a changed one.
    pub(super) secret: Option<EndpointSecret>,
    pub(super) req: Sender<Request>,
    /// The write lane: prompts, Stop and dock answers.
    pub(super) write: Sender<Write>,
    pub(super) inbox: Receiver<Incoming>,
    pub(super) stream: Stream,
    /// The sessions whose messages and info were asked for.
    pub(super) sessions: std::sync::Arc<HashSet<String>>,
    /// Sessions looked up because one asked something: a subagent's ask
    /// shows on its parent's pane once its parent is known.
    looked: HashSet<String>,
    /// When to ask the phux server again while the stream is down: the
    /// service may have moved or stopped.
    pub(super) recheck: Option<Instant>,
    pub(super) rechecks: u32,
    /// Where the pickers' catalog reads go: the server this connection
    /// reaches, with its credential. `None` for a test's plugged lanes.
    server: Option<Server>,
    wake: Waker,
    /// Catalogs read, as they land.
    pub(super) catalogs: (Sender<Catalog>, Receiver<Catalog>),
    /// The directories whose catalog is being read.
    pub(super) reading: HashSet<String>,
}

impl std::fmt::Debug for Conn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Conn")
            .field("secret", &self.secret)
            .field("stream", &self.stream)
            .field("sessions", &self.sessions.len())
            .field("reading", &self.reading.len())
            .finish_non_exhaustive()
    }
}

impl Conn {
    /// Read the catalog for `directory` unless a read is under way. True
    /// when one is under way now.
    pub(super) fn read_catalog(&mut self, directory: &str) -> bool {
        if self.reading.contains(directory) {
            return true;
        }
        let started = match &self.server {
            Some(server) => catalog::spawn(
                server.clone(),
                directory.to_owned(),
                self.catalogs.0.clone(),
                self.wake.clone(),
            ),
            // A test's lanes: the test answers.
            None => true,
        };
        if started {
            self.reading.insert(directory.to_owned());
        }
        started
    }
}

impl Conn {
    pub(super) fn ask(&self, id: &str) {
        let _ = self.req.send(Request::Session(id.to_owned()));
        let _ = self.req.send(Request::Info(id.to_owned()));
        self.ask_pending(id);
    }

    /// The session's open permissions and questions, read again.
    pub(super) fn ask_pending(&self, id: &str) {
        let _ = self.req.send(Request::Pending {
            session: id.to_owned(),
            directory: None,
            epoch: 0,
        });
    }
}

impl Conn {
    /// A prompt sent from elsewhere (phux's ACP host, another client) was
    /// delivered from the session's inbox: the stream carries no user
    /// message for it, so read the session's messages again. Every
    /// followed session when the event doesn't name one.
    fn delivered(&self, data: &serde_json::Value) {
        match data["sessionID"].as_str() {
            Some(id) if self.sessions.contains(id) => self.ask(id),
            Some(_) => {}
            None => self.sessions.iter().for_each(|id| self.ask(id)),
        }
    }
}

impl Conn {
    /// Ask who the session behind a request is when it is none this
    /// connection follows, once: its info names its parent.
    fn look_up(&mut self, data: &serde_json::Value) {
        let asked = data["form"]["sessionID"]
            .as_str()
            .or_else(|| data["sessionID"].as_str());
        let Some(id) = asked else { return };
        if self.sessions.contains(id) || !self.looked.insert(id.to_owned()) {
            return;
        }
        let _ = self.req.send(Request::Lookup(id.to_owned()));
    }
}

/// Whether `ty` ends a session's run.
fn run_ended(ty: &str) -> bool {
    matches!(
        ty,
        "session.execution.succeeded"
            | "session.execution.failed"
            | "session.execution.interrupted"
    )
}

/// Which panes a connection's news stops.
pub(super) enum Stop {
    /// Every pane on the connection to this URL.
    Conn,
    /// The panes showing this OpenCode session.
    Session(String),
}

impl Conn {
    /// Fold `m`, heard on the connection to `url`, into its state: a stream
    /// that came back asks for every followed session again (anything may
    /// have changed in the gap), and one that is down asks the phux server
    /// again after a while. A refused password or an unknown session is
    /// what to stop.
    pub(super) fn hear(&mut self, m: &Incoming, now: Instant) -> Option<(Stop, Why)> {
        match m {
            Incoming::Opened | Incoming::Reconnected => {
                self.stream = Stream::Live;
                self.rechecks = 0;
                self.recheck = None;
                if matches!(m, Incoming::Reconnected) {
                    self.sessions.iter().for_each(|id| self.ask(id));
                }
                None
            }
            Incoming::StreamDown(_) | Incoming::Unanswered(_) => {
                self.stream = Stream::Down;
                let wait = backoff(self.rechecks + 2);
                self.recheck.get_or_insert(now + wait);
                None
            }
            Incoming::Event { ty, data } if ty == "session.inbox.delivered" => {
                self.delivered(data);
                None
            }
            Incoming::Event { ty, data } if ty == "permission.asked" || ty == "form.created" => {
                self.look_up(data);
                None
            }
            Incoming::Event { ty, data } if run_ended(ty) => {
                // A tool stopped while it waited on a permission drops the
                // request without `permission.replied`: read them again.
                if let Some(id) = data["sessionID"].as_str() {
                    self.ask_pending(id);
                }
                None
            }
            Incoming::Failed(error) => match error.status()? {
                401 | 403 => Some((Stop::Conn, Why::Rejected)),
                // Only a read says the session is gone: a write's 404 is an
                // answer to a request already settled (`compose`).
                404 if error.method == "GET" => self
                    .sessions
                    .iter()
                    .find(|id| error.path.contains(id.as_str()))
                    .map(|id| (Stop::Session(id.clone()), Why::UnknownSession)),
                _ => None,
            },
            _ => None,
        }
    }
}

/// A connection to `target`, following `sessions` already.
pub(super) fn open(
    generation: u64,
    target: Target,
    sessions: HashSet<String>,
    waker: &Waker,
) -> Conn {
    let mut server = Server::anonymous(&target.url);
    if let Some(secret) = &target.secret {
        server = server.with_password(secret.expose());
    }
    if target.remote {
        server = server.with_remote_files();
    }
    let (req, write, inbox) = client::connect(server.clone(), waker.clone());
    Conn {
        generation,
        secret: target.secret,
        req,
        write,
        inbox,
        stream: Stream::Connecting,
        sessions: sessions.into(),
        looked: HashSet::new(),
        recheck: None,
        rechecks: 0,
        server: Some(server),
        wake: waker.clone(),
        catalogs: channel(),
        reading: HashSet::new(),
    }
}

/// A connection with no workers: the test reads its writes and speaks for
/// OpenCode.
#[cfg(test)]
pub(super) fn plugged(
    generation: u64,
    sessions: HashSet<String>,
) -> (Conn, Receiver<Write>, Sender<Incoming>) {
    let (req, _) = std::sync::mpsc::channel();
    let (write, writes) = std::sync::mpsc::channel();
    let (said, inbox) = std::sync::mpsc::channel();
    let conn = Conn {
        generation,
        secret: None,
        req,
        write,
        inbox,
        stream: Stream::Live,
        sessions: sessions.into(),
        looked: HashSet::new(),
        recheck: None,
        rechecks: 0,
        server: None,
        wake: std::sync::Arc::new(|| {}),
        catalogs: channel(),
        reading: HashSet::new(),
    };
    (conn, writes, said)
}
