//! One connection to an OpenCode server: opencode-kit's workers, the
//! sessions followed on it, and what its news means for the panes. Writes
//! (a prompt, Stop, a dock's answer) go on its write lane only from a pane
//! that holds the endpoint (`compose`).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

use opencode_kit::async_task::{AsyncQueue, BoxFuture};
use opencode_kit::client::{self, Incoming, Request, Server, Write};
use phux_protocol::agent_endpoint::EndpointSecret;
use rune::Waker;

use super::catalog::{self, Catalog};
use super::{Stream, Target};

mod hear;
pub(super) use hear::{Heard, Stop};

/// Maximum subagent session ids cached in `Conn::looked`.
const MAX_LOOKED: usize = 256;

/// Pending retry (or permanent error) for a session whose message read failed.
#[derive(Debug, Clone)]
pub(super) struct ReadRetry {
    pub(super) tries: u32,
    pub(super) retry_at: Option<Instant>,
    pub(super) message: String,
}

/// One OpenCode server, and the sessions this window follows on it.
pub(super) struct Conn {
    /// Monotonic local generation identifying this connection instance without
    /// exposing any credential.
    pub(super) generation: u64,
    /// The credential it was opened with, to tell a changed one.
    pub(super) secret: Option<EndpointSecret>,
    pub(super) req: Lane<Request>,
    /// The write lane: prompts, Stop and dock answers.
    pub(super) write: Lane<Write>,
    pub(super) inbox: Receiver<Incoming>,
    pub(super) stream: Stream,
    /// The sessions whose messages and info were asked for.
    pub(super) sessions: Arc<HashSet<String>>,
    /// Sessions looked up because one asked something: a subagent's ask
    /// shows on its parent's pane once its parent is known.
    looked: HashSet<String>,
    /// True coalescing (in-flight + follow-up dirty bit) so bursts never stack
    /// duplicate serial GETs on the single fetch worker.
    fetching_messages: HashSet<String>,
    dirty_messages: HashSet<String>,
    fetching_info: HashSet<String>,
    pending_in_flight: HashMap<String, u64>,
    dirty_pending: HashSet<String>,
    /// Monotonic revision for `Request::Pending` snapshots, SSE decision
    /// events, and HTTP settlements so delayed snapshots cannot overwrite
    /// newer decision state.
    pending_epoch: u64,
    pending_epochs: HashMap<String, u64>,
    /// Message read failures (transient ones scheduled for bounded retry;
    /// permanent ones shown with manual Retry and no timer loop).
    pub(super) read_retries: HashMap<String, ReadRetry>,
    /// When to ask the phux server again while the stream is down: the
    /// service may have moved or stopped.
    pub(super) recheck: Option<Instant>,
    pub(super) rechecks: u32,
    /// Where the pickers' catalog reads go: the server this connection
    /// reaches, with its credential. `None` for a test's plugged lanes.
    server: Option<Server>,
    wake: Waker,
    /// Set on drop so detached catalog/media workers stop before issuing more
    /// authenticated requests.
    cancelled: Arc<AtomicBool>,
    /// Set by catalog or media workers on HTTP 401/403 so `Live::drain`
    /// retires this connection with `Why::Rejected`.
    pub(super) auth_rejected: Arc<AtomicBool>,
    /// Catalogs read, as they land.
    pub(super) catalogs: (Sender<Catalog>, Receiver<Catalog>),
    /// The directories whose catalog is being read.
    pub(super) reading: HashSet<String>,
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

/// Where a connection's requests or writes go: OpenCode's worker queue,
/// or a test's channel, which hands each write over before `send` returns.
pub(crate) enum Lane<T> {
    Queue(AsyncQueue<T>),
    #[cfg(test)]
    Channel(Sender<T>),
}

impl<T: Send + 'static> Lane<T> {
    pub(crate) fn send(&self, value: T) -> Result<(), std::sync::mpsc::SendError<T>> {
        match self {
            Self::Queue(queue) => queue.send(value),
            #[cfg(test)]
            Self::Channel(channel) => channel.send(value),
        }
    }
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
                Arc::clone(&self.cancelled),
                Arc::clone(&self.auth_rejected),
            ),
            // A test's lanes: the test answers.
            None => true,
        };
        if started {
            self.reading.insert(directory.to_owned());
        }
        started
    }

    pub(super) const fn has_server(&self) -> bool {
        self.server.is_some()
    }

    /// Authenticated, cancellation-aware `media:` ref fetcher backed by this
    /// connection's OpenCode server. Flags `auth_rejected` on HTTP 401/403.
    pub(super) fn media_fetcher(&self) -> Option<session_view::images::Fetch> {
        let server = self.server.clone()?;
        let cancelled = Arc::clone(&self.cancelled);
        let auth_rejected = Arc::clone(&self.auth_rejected);
        let wake = self.wake.clone();
        let fetch: session_view::images::Fetch = Arc::new(move |hash: &str| {
            let server = server.clone();
            let cancelled = Arc::clone(&cancelled);
            let auth_rejected = Arc::clone(&auth_rejected);
            let wake = wake.clone();
            let hash = hash.to_owned();
            let future: BoxFuture<'static, Result<Vec<u8>, String>> = Box::pin(async move {
                if cancelled.load(Ordering::Relaxed) {
                    return Err("connection closed".to_owned());
                }
                server.media(&hash).await.map_err(|error| {
                    if matches!(error.status(), Some(401 | 403)) {
                        auth_rejected.store(true, Ordering::Release);
                        wake();
                    }
                    error.to_string()
                })
            });
            future
        });
        Some(fetch)
    }

    pub(super) fn ask(&mut self, id: &str) {
        self.ask_messages(id);
        self.ask_info(id);
        self.ask_pending(id);
    }

    pub(super) fn ask_messages(&mut self, id: &str) {
        if self.fetching_messages.contains(id) {
            self.dirty_messages.insert(id.to_owned());
            return;
        }
        if self.req.send(Request::Session(id.to_owned())).is_ok() {
            self.fetching_messages.insert(id.to_owned());
        }
    }

    pub(super) fn ask_info(&mut self, id: &str) {
        if self.fetching_info.contains(id) {
            return;
        }
        if self.req.send(Request::Info(id.to_owned())).is_ok() {
            self.fetching_info.insert(id.to_owned());
        }
    }

    /// Force a fresh message read (for example after a gapped step ends or an
    /// explicit Retry), coalescing cleanly if one is already in flight.
    pub(super) fn force_ask_messages(&mut self, id: &str) {
        self.read_retries.remove(id);
        self.ask_messages(id);
    }

    /// The session's open permissions and questions, read again under a fresh
    /// monotonic epoch so delayed HTTP snapshots cannot overwrite newer SSE
    /// decision events.
    pub(super) fn ask_pending(&mut self, id: &str) {
        if !self.tracks_session(id) {
            return;
        }
        if self.pending_in_flight.contains_key(id) {
            self.dirty_pending.insert(id.to_owned());
            return;
        }
        let epoch = self.bump_pending_epoch(id);
        let sent = self.req.send(Request::Pending {
            session: id.to_owned(),
            directory: None,
            epoch,
        });
        if sent.is_ok() {
            self.pending_in_flight.insert(id.to_owned(), epoch);
        }
    }

    fn tracks_session(&self, id: &str) -> bool {
        self.sessions.contains(id) || self.looked.contains(id)
    }

    fn bump_pending_epoch(&mut self, id: &str) -> u64 {
        self.pending_epoch += 1;
        let epoch = self.pending_epoch;
        if self.tracks_session(id) {
            self.pending_epochs.insert(id.to_owned(), epoch);
        }
        epoch
    }

    fn bump_all_followed_pending_epochs(&mut self) {
        let ids: Vec<String> = self.sessions.iter().cloned().collect();
        for id in ids {
            self.bump_pending_epoch(&id);
        }
    }

    fn bump_pending_from_event(&mut self, data: &serde_json::Value) {
        let session = data["form"]["sessionID"]
            .as_str()
            .or_else(|| data["sessionID"].as_str());
        match session {
            Some(id) if self.tracks_session(id) => {
                self.bump_pending_epoch(id);
            }
            Some(_) => {}
            None => self.bump_all_followed_pending_epochs(),
        }
    }

    /// Drop per-session bookkeeping for sessions this connection no longer
    /// follows.
    pub(super) fn prune_session_state(&mut self) {
        let sessions = &self.sessions;
        let looked = &self.looked;
        self.read_retries.retain(|id, _| sessions.contains(id));
        self.fetching_messages.retain(|id| sessions.contains(id));
        self.dirty_messages.retain(|id| sessions.contains(id));
        self.fetching_info.retain(|id| sessions.contains(id));
        self.pending_in_flight
            .retain(|id, _| sessions.contains(id) || looked.contains(id));
        self.dirty_pending
            .retain(|id| sessions.contains(id) || looked.contains(id));
        self.pending_epochs
            .retain(|id, _| sessions.contains(id) || looked.contains(id));
    }

    /// Trigger any failed transcript read retries that are due at `now`.
    pub(super) fn due_reads(&mut self, now: Instant) -> bool {
        let due: Vec<String> = self
            .read_retries
            .iter_mut()
            .filter_map(|(session, retry)| {
                let due = retry.retry_at.is_some_and(|at| at <= now);
                if due && self.sessions.contains(session) {
                    retry.retry_at = None;
                    Some(session.clone())
                } else {
                    None
                }
            })
            .collect();
        let fired = !due.is_empty();
        for id in due {
            self.ask(&id);
        }
        fired
    }

    pub(super) fn next_read_retry(&self) -> Option<Instant> {
        self.read_retries
            .iter()
            .filter(|(session, _)| self.sessions.contains(*session))
            .filter_map(|(_, retry)| retry.retry_at)
            .min()
    }

    pub(super) fn loading_error(&self, session: &str) -> Option<&str> {
        self.read_retries
            .get(session)
            .map(|retry| retry.message.as_str())
    }

    /// A prompt sent from elsewhere (phux's ACP host, another client) was
    /// delivered from the session's inbox: the stream carries no user
    /// message for it, so read the session's messages again (coalesced).
    fn delivered(&mut self, data: &serde_json::Value) {
        match data["sessionID"].as_str() {
            Some(id) if self.sessions.contains(id) => self.ask_messages(id),
            Some(_) => {}
            None => {
                let ids: Vec<String> = self.sessions.iter().cloned().collect();
                for id in ids {
                    self.ask_messages(&id);
                }
            }
        }
    }

    /// Ask who the session behind a request is when it is none this
    /// connection follows, once: its info names its parent.
    fn look_up(&mut self, data: &serde_json::Value) {
        let asked = data["form"]["sessionID"]
            .as_str()
            .or_else(|| data["sessionID"].as_str());
        let Some(id) = asked else { return };
        if self.sessions.contains(id)
            || self.looked.len() >= MAX_LOOKED
            || !self.looked.insert(id.to_owned())
        {
            return;
        }
        let _ = self.req.send(Request::Lookup(id.to_owned()));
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
    let (req, write) = (Lane::Queue(req), Lane::Queue(write));
    Conn {
        generation,
        secret: target.secret,
        req,
        write,
        inbox,
        stream: Stream::Connecting,
        sessions: sessions.into(),
        looked: HashSet::new(),
        fetching_messages: HashSet::new(),
        dirty_messages: HashSet::new(),
        fetching_info: HashSet::new(),
        pending_in_flight: HashMap::new(),
        dirty_pending: HashSet::new(),
        pending_epoch: 0,
        pending_epochs: HashMap::new(),
        read_retries: HashMap::new(),
        recheck: None,
        rechecks: 0,
        server: Some(server),
        wake: waker.clone(),
        cancelled: Arc::new(AtomicBool::new(false)),
        auth_rejected: Arc::new(AtomicBool::new(false)),
        catalogs: channel(),
        reading: HashSet::new(),
    }
}

/// A connection with no workers: the test reads its requests and writes and
/// speaks for OpenCode.
#[cfg(test)]
pub(super) fn plugged_with_reqs(
    generation: u64,
    sessions: HashSet<String>,
) -> (Conn, Receiver<Request>, Receiver<Write>, Sender<Incoming>) {
    let (req, reqs) = std::sync::mpsc::channel();
    let (write, writes) = std::sync::mpsc::channel();
    let (req, write) = (Lane::Channel(req), Lane::Channel(write));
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
        fetching_messages: HashSet::new(),
        dirty_messages: HashSet::new(),
        fetching_info: HashSet::new(),
        pending_in_flight: HashMap::new(),
        dirty_pending: HashSet::new(),
        pending_epoch: 0,
        pending_epochs: HashMap::new(),
        read_retries: HashMap::new(),
        recheck: None,
        rechecks: 0,
        server: None,
        wake: Arc::new(|| {}),
        cancelled: Arc::new(AtomicBool::new(false)),
        auth_rejected: Arc::new(AtomicBool::new(false)),
        catalogs: channel(),
        reading: HashSet::new(),
    };
    (conn, reqs, writes, said)
}
