//! One connection to an OpenCode server: opencode-kit's workers, the
//! sessions followed on it, and what its news means for the panes.

use std::collections::HashSet;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

use opencode_kit::client::{self, Incoming, Request, Server, Write};
use phux_protocol::agent_endpoint::EndpointSecret;
use rune::Waker;

use super::{Stream, Target, backoff};
use crate::features::opencode::why::Why;

/// One OpenCode server, and the sessions this window follows on it.
pub(super) struct Conn {
    /// The credential it was opened with, to tell a changed one.
    pub(super) secret: Option<EndpointSecret>,
    pub(super) req: Sender<Request>,
    /// Held so the workers keep running; nothing is ever sent on it.
    _write: Sender<Write>,
    pub(super) inbox: Receiver<Incoming>,
    pub(super) stream: Stream,
    /// The sessions whose messages and info were asked for.
    pub(super) sessions: HashSet<String>,
    /// When to ask the phux server again while the stream is down: the
    /// service may have moved or stopped.
    pub(super) recheck: Option<Instant>,
    pub(super) rechecks: u32,
}

impl std::fmt::Debug for Conn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Conn")
            .field("secret", &self.secret)
            .field("stream", &self.stream)
            .field("sessions", &self.sessions.len())
            .finish_non_exhaustive()
    }
}

impl Conn {
    pub(super) fn ask(&self, id: &str) {
        let _ = self.req.send(Request::Session(id.to_owned()));
        let _ = self.req.send(Request::Info(id.to_owned()));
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

/// Which panes a connection's news stops.
pub(super) enum Stop {
    /// Every pane on the connection to this URL.
    Conn(String),
    /// The panes showing this OpenCode session.
    Session(String),
}

impl Conn {
    /// Fold `m`, heard on the connection to `url`, into its state: a stream
    /// that came back asks for every followed session again (anything may
    /// have changed in the gap), and one that is down asks the phux server
    /// again after a while. A refused password or an unknown session is
    /// what to stop.
    pub(super) fn hear(&mut self, url: &str, m: &Incoming, now: Instant) -> Option<(Stop, Why)> {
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
            Incoming::Failed(error) => match error.status()? {
                401 | 403 => Some((Stop::Conn(url.to_owned()), Why::Rejected)),
                404 => self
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
pub(super) fn open(target: Target, sessions: HashSet<String>, waker: &Waker) -> Conn {
    let mut server = Server::anonymous(&target.url);
    if let Some(secret) = &target.secret {
        server = server.with_password(secret.expose());
    }
    if target.remote {
        server = server.with_remote_files();
    }
    let (req, write, inbox) = client::connect(server, waker.clone());
    Conn {
        secret: target.secret,
        req,
        _write: write,
        inbox,
        stream: Stream::Connecting,
        sessions,
        recheck: None,
        rechecks: 0,
    }
}
