//! Where a timeline's transcript comes from: the OpenCode server behind each
//! agent session on screen, as the phux server names it.
//!
//! A pane that is shown asks its server once (`AGENT_SESSION_ENDPOINT`,
//! `docs/protocol-files.md#agent-provider-endpoints`). The answer is a
//! loopback URL on the server's machine and its credential: this window
//! connects to it directly, or through a forward of its port when the
//! server is another machine. A refusal is a [`Why`] the pane shows, asked
//! again with backoff while it may still change. One connection serves
//! every pane whose answer is the same server.
//!
//! The credential lives only here, in [`EndpointSecret`] (redacted under
//! `Debug`, zeroed on drop), and in the connection's workers, which end
//! when the connection drops. A pane that leaves the screen drops its
//! state, a connection no pane uses drops, and a different phux client (a
//! new machine, a new connection) drops everything. Nothing is persisted,
//! and the client never reads OpenCode's `service.json` itself. It reads
//! messages, session info, open requests and the event stream; a pane that
//! holds the endpoint also writes on it (`compose`).

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use opencode_kit::client::{Incoming, Write};
use phux_client_runtime::Client;
use phux_client_runtime::control::EndpointError;
use phux_protocol::agent_endpoint::{EndpointAnswer, EndpointAuth, EndpointSecret};
use phux_protocol::ids::ResourceId;
use rune::Waker;

use self::catalog::Catalog;
use self::conn::{Conn, Stop, open};
use super::why::Why;

pub(super) mod catalog;
mod conn;
mod retire;
#[cfg(test)]
mod tests;

/// An event, the sessions subscribed at receipt, and the connection generation.
type Delivery = (Incoming, Arc<HashSet<String>>, u64);

/// The user name OpenCode's Basic auth takes; `Server::with_password`
/// sends no other.
const USERNAME: &str = "opencode";

/// The first wait before asking again, doubled each time up to [`MOST`].
const FIRST: Duration = Duration::from_secs(2);
/// The longest wait between two asks.
const MOST: Duration = Duration::from_secs(60);

/// The wait before the `tries`th ask again: 2 s, 4 s, 8 s ... 60 s.
fn backoff(tries: u32) -> Duration {
    FIRST
        .saturating_mul(1 << tries.saturating_sub(1).min(5))
        .min(MOST)
}

/// How the event stream is doing, for the pane's header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Stream {
    #[default]
    Connecting,
    Live,
    Down,
}

/// What a pane draws for its session's connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Seen<'a> {
    /// Asking the phux server, the first time.
    Looking,
    /// Connected; the stream as it is.
    Open(Stream),
    /// Not live, and why.
    Stopped(&'a Why),
}

/// The exact endpoint connection a pane handed a write to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ReceiptLane {
    pub(super) pane: ResourceId,
    pub(super) generation: u64,
}

/// Where one shown pane's session stands.
#[derive(Debug)]
enum Reach {
    /// Ask the phux server at `at`; `why` stopped the last try, if any.
    Due { at: Instant, why: Option<Why> },
    /// Asked; the answer comes on [`Live::answers`].
    Asking { why: Option<Why> },
    /// Rechecking authorization. Keep the old receipt inbox until the
    /// answer settles, but do not send new writes through it.
    Rechecking { url: String, generation: u64 },
    /// Refused, and asking again won't change that until the pane is
    /// shown again.
    Stopped { why: Why },
    /// Following the session on the connection to `url`.
    Open { url: String },
}

impl Reach {
    fn receipt_url(&self) -> Option<&str> {
        match self {
            Self::Open { url } | Self::Rechecking { url, .. } => Some(url),
            _ => None,
        }
    }

    fn follows(&self, url: &str, generation: u64) -> bool {
        self.receipt_url() == Some(url)
            && !matches!(self, Self::Rechecking { generation: old, .. } if *old != generation)
    }
}

#[derive(Debug)]
struct Pane {
    /// OpenCode's own id for the session.
    native: String,
    reach: Reach,
    /// Asks in a row that did not connect, for the backoff.
    tries: u32,
}

/// One answer from the phux server, for the pane `id` asked as `ask`.
pub(super) struct Answer {
    pub(super) id: ResourceId,
    ask: u64,
    pub(super) result: Result<EndpointAnswer, EndpointError>,
}

/// An answer settled into what to connect to: a URL that reaches the
/// OpenCode server from here, and its credential.
pub(super) struct Target {
    pub(super) url: String,
    pub(super) secret: Option<EndpointSecret>,
    /// The server's files are another machine's.
    pub(super) remote: bool,
}

impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Target")
            .field("url", &self.url)
            .field("secret", &self.secret)
            .field("remote", &self.remote)
            .finish()
    }
}

/// The credential `auth` asks this window to send, or why it can't.
pub(super) fn credential(auth: EndpointAuth) -> Result<Option<EndpointSecret>, Why> {
    match auth {
        EndpointAuth::None => Ok(None),
        EndpointAuth::Basic { username, password } if username == USERNAME => Ok(Some(password)),
        EndpointAuth::Basic { .. } | EndpointAuth::Unknown => Err(Why::Auth),
    }
}

/// Every shown pane's connection to its OpenCode server.
pub(crate) struct Live {
    /// The phux client the answers came through; another one starts over.
    client: Option<Weak<Client>>,
    /// The server incarnation (`HELLO` server id) on [`Self::client`].
    server: Option<Vec<u8>>,
    panes: HashMap<ResourceId, Pane>,
    /// Open connections, by the URL they reach from here.
    conns: HashMap<String, Conn>,
    answers: (Sender<Answer>, Receiver<Answer>),
    /// Each ask's number, so an answer for a pane since hidden, or for an
    /// earlier client, is dropped.
    asks: HashMap<ResourceId, u64>,
    next_ask: u64,
    /// Monotonic local generation per opened `Conn`.
    next_conn: u64,
}

impl Default for Live {
    fn default() -> Self {
        Self {
            client: None,
            server: None,
            panes: HashMap::new(),
            conns: HashMap::new(),
            answers: channel(),
            asks: HashMap::new(),
            next_ask: 0,
            next_conn: 0,
        }
    }
}

impl std::fmt::Debug for Live {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Live")
            .field("panes", &self.panes)
            .field("conns", &self.conns)
            .finish_non_exhaustive()
    }
}

impl Live {
    /// Read-only source match used by synchronous native input before `keep`.
    pub(super) fn matches_source(&self, client: &Arc<Client>, server: Option<&[u8]>) -> bool {
        let Some(held_client) = self.client.as_ref() else {
            return false;
        };
        if !std::ptr::eq(held_client.as_ptr(), Arc::as_ptr(client)) {
            return false;
        }
        self.server.as_deref() == server
    }

    /// The panes on screen are `shown` (each resource and its OpenCode
    /// session): a new one is asked for now, and one no longer shown drops,
    /// with any connection no pane uses.
    pub(super) fn show(&mut self, shown: &[(ResourceId, String)], now: Instant) -> bool {
        let before = self.panes.len();
        self.panes
            .retain(|id, _| shown.iter().any(|(on, _)| on == id));
        let mut changed = self.panes.len() != before;
        for (id, native) in shown {
            if self.panes.contains_key(id) {
                continue;
            }
            let reach =
                id.host()
                    .map_or(Reach::Due { at: now, why: None }, |host| Reach::Stopped {
                        why: Why::Satellite(host.to_string()),
                    });
            let pane = Pane {
                native: native.clone(),
                reach,
                tries: 0,
            };
            self.panes.insert(id.clone(), pane);
            changed = true;
        }
        let asks_before = self.asks.len();
        self.asks.retain(|id, _| self.panes.contains_key(id));
        if asks_before > 0 && self.asks.is_empty() {
            // No pane awaits an endpoint answer: replace the channel so any
            // queued stale credential drops and zeroizes immediately.
            self.answers = channel();
        }
        self.prune();
        changed
    }

    /// Drop each connection no pane follows a session on.
    fn prune(&mut self) {
        let panes = &self.panes;
        self.conns.retain(|url, conn| {
            let follows = |pane: &Pane| pane.reach.follows(url, conn.generation);
            Arc::make_mut(&mut conn.sessions).retain(|session| {
                panes
                    .values()
                    .filter(|pane| follows(pane))
                    .any(|pane| &pane.native == session)
            });
            panes.values().any(follows)
        });
    }

    /// The panes due an ask at `now`, each marked asked under a fresh
    /// number; a connection whose stream has been down a while asks again
    /// for each of its panes.
    pub(super) fn due(&mut self, now: Instant) -> Vec<(ResourceId, u64)> {
        let rechecked: HashMap<String, u64> = self
            .conns
            .iter_mut()
            .filter(|(_, conn)| conn.recheck.is_some_and(|at| at <= now))
            .map(|(url, conn)| {
                conn.recheck = None;
                conn.rechecks += 1;
                (url.clone(), conn.generation)
            })
            .collect();
        let mut asks = Vec::new();
        for (id, pane) in &mut self.panes {
            pane.reach = match &mut pane.reach {
                Reach::Due { at, why } if *at <= now => Reach::Asking { why: why.take() },
                Reach::Open { url } => {
                    let Some(&generation) = rechecked.get(url) else {
                        continue;
                    };
                    Reach::Rechecking {
                        url: url.clone(),
                        generation,
                    }
                }
                _ => continue,
            };
            self.next_ask += 1;
            self.asks.insert(id.clone(), self.next_ask);
            asks.push((id.clone(), self.next_ask));
        }
        asks
    }

    /// A sender for one ask's answer.
    pub(super) fn answerer(
        &self,
        id: ResourceId,
        ask: u64,
    ) -> impl FnOnce(Result<EndpointAnswer, EndpointError>) + Send + 'static {
        let sender = self.answers.0.clone();
        move |result| {
            let _ = sender.send(Answer { id, ask, result });
        }
    }

    /// The answers that came in for panes still waiting on them.
    pub(super) fn answers(&self) -> Vec<Answer> {
        self.answers
            .1
            .try_iter()
            .filter(|answer| self.asks.get(&answer.id) == Some(&answer.ask))
            .collect()
    }

    /// Pane `id` can't connect, for `why`: asked again after a backoff
    /// when that may help.
    pub(super) fn stop(&mut self, id: &ResourceId, why: Why, now: Instant) {
        self.finish_ask(id);
        let Some(pane) = self.panes.get_mut(id) else {
            return;
        };
        pane.reach = if why.retries() {
            pane.tries += 1;
            Reach::Due {
                at: now + backoff(pane.tries),
                why: Some(why),
            }
        } else {
            Reach::Stopped { why }
        };
        self.prune();
    }

    /// Follow pane `id`'s session on `target`: one connection per URL, kept
    /// while its credential stays the same and replaced (asking each of its
    /// sessions again) when it changes.
    pub(super) fn connect(&mut self, id: &ResourceId, target: Target, waker: Option<&Waker>) {
        self.finish_ask(id);
        let Some(pane) = self.panes.get_mut(id) else {
            return;
        };
        // A window that never set up (a test) is polled without waking.
        let waker = waker.cloned().unwrap_or_else(|| Arc::new(|| {}));
        let native = pane.native.clone();
        let url = target.url.clone();
        pane.tries = 0;
        pane.reach = Reach::Open { url: url.clone() };
        let kept = self
            .conns
            .get(&url)
            .is_some_and(|conn| conn.secret == target.secret);
        if !kept {
            let sessions = self
                .panes
                .values()
                .filter_map(|pane| match &pane.reach {
                    Reach::Open { url: open } if open == &url => Some(pane.native.clone()),
                    _ => None,
                })
                .collect();
            self.next_conn += 1;
            let conn = open(self.next_conn, target, sessions, &waker);
            conn.sessions.iter().for_each(|session| conn.ask(session));
            self.conns.insert(url.clone(), conn);
        }
        if let Some(conn) = self.conns.get_mut(&url)
            && Arc::make_mut(&mut conn.sessions).insert(native.clone())
        {
            conn.ask(&native);
        }
        self.prune();
    }

    fn finish_ask(&mut self, id: &ResourceId) {
        if self.asks.remove(id).is_some() && self.asks.is_empty() {
            self.answers = channel();
        }
    }

    /// When the next ask is due, for the window's next wake.
    pub(super) fn next(&self, now: Instant) -> Option<Duration> {
        let panes = self.panes.values().filter_map(|pane| match &pane.reach {
            Reach::Due { at, .. } => Some(*at),
            _ => None,
        });
        let conns = self.conns.values().filter_map(|conn| conn.recheck);
        panes
            .chain(conns)
            .min()
            .map(|at| at.saturating_duration_since(now))
    }

    /// What pane `id` draws for its connection, when it is shown.
    pub(super) fn seen(&self, id: &ResourceId) -> Option<Seen<'_>> {
        let pane = self.panes.get(id)?;
        Some(match &pane.reach {
            Reach::Due { why: Some(why), .. }
            | Reach::Asking { why: Some(why) }
            | Reach::Stopped { why } => Seen::Stopped(why),
            Reach::Due { why: None, .. }
            | Reach::Asking { why: None }
            | Reach::Rechecking { .. } => Seen::Looking,
            Reach::Open { url } => {
                Seen::Open(self.conns.get(url).map_or(Stream::Connecting, |c| c.stream))
            }
        })
    }

    /// Where pane `id` writes to its session: the connection it follows
    /// the session on. Only a pane whose endpoint the phux server handed
    /// out has one, so a window without input on the session never writes.
    pub(super) fn writer(&self, id: &ResourceId) -> Option<(&Sender<Write>, u64)> {
        let conn = self.conns.get(self.url(id)?)?;
        Some((&conn.write, conn.generation))
    }

    /// The URL of the connection pane `id` follows its session on.
    pub(super) fn url(&self, id: &ResourceId) -> Option<&str> {
        match &self.panes.get(id)?.reach {
            Reach::Open { url } => Some(url),
            _ => None,
        }
    }

    /// Monotonic local generation of the open connection pane `id` uses.
    pub(super) fn conn_generation(&self, id: &ResourceId) -> Option<u64> {
        self.writer(id).map(|(_, generation)| generation)
    }

    pub(super) fn has_receipt_lane(&self, lane: &ReceiptLane) -> bool {
        self.panes
            .get(&lane.pane)
            .and_then(|pane| {
                let url = pane.reach.receipt_url()?;
                pane.reach.follows(url, lane.generation).then_some(url)
            })
            .and_then(|url| self.conns.get(url))
            .is_some_and(|conn| conn.generation == lane.generation)
    }

    /// Read the pickers' catalog for `directory` on pane `id`'s connection,
    /// unless a read is under way. True when one is under way now.
    pub(super) fn read_catalog(&mut self, id: &ResourceId, directory: &str) -> bool {
        let Some(url) = self.url(id).map(str::to_owned) else {
            return false;
        };
        self.conns
            .get_mut(&url)
            .is_some_and(|conn| conn.read_catalog(directory))
    }

    /// The catalogs that landed since the last look, each with the URL of
    /// the connection that read it.
    pub(super) fn catalogs(&mut self) -> Vec<(String, Catalog)> {
        let mut landed = Vec::new();
        for (url, conn) in &mut self.conns {
            while let Ok(catalog) = conn.catalogs.1.try_recv() {
                conn.reading.remove(&catalog.directory);
                landed.push((url.clone(), catalog));
            }
        }
        landed
    }

    /// Where a test answers the catalog reads on the connection to `url`,
    /// and the directories asked for so far.
    #[cfg(test)]
    pub(super) fn catalog_lane(
        &self,
        url: &str,
    ) -> (std::sync::mpsc::Sender<Catalog>, Vec<String>) {
        let conn = self.conns.get(url).expect("a connection");
        (
            conn.catalogs.0.clone(),
            conn.reading.iter().cloned().collect(),
        )
    }

    /// Open pane `id` on a connection to `url` whose lanes the test holds:
    /// what the window writes, and what OpenCode says.
    #[cfg(test)]
    pub(super) fn plug(
        &mut self,
        id: &ResourceId,
        url: &str,
    ) -> (std::sync::mpsc::Receiver<Write>, Sender<Incoming>) {
        let pane = self.panes.get_mut(id).expect("a shown pane");
        pane.reach = Reach::Open {
            url: url.to_owned(),
        };
        let sessions = HashSet::from([pane.native.clone()]);
        self.next_conn += 1;
        let (conn, writes, said) = conn::plugged(self.next_conn, sessions);
        self.conns.insert(url.to_owned(), conn);
        (writes, said)
    }

    /// Whether any connection, and so any credential, is held.
    #[cfg(test)]
    pub(super) fn holds_credential(&self) -> bool {
        !self.conns.is_empty()
    }

    /// Count and drain any raw queued answers sitting in the answer channel.
    #[cfg(test)]
    pub(super) fn drain_queued_answers(&self) -> usize {
        self.answers.1.try_iter().count()
    }

    /// What arrived since the last drain, each with the sessions its
    /// connection follows. A refused password, or a session OpenCode
    /// doesn't have, stops its panes.
    pub(super) fn drain(&mut self, now: Instant) -> Vec<Delivery> {
        let mut heard = Vec::new();
        let mut stops = Vec::new();
        for (url, conn) in &mut self.conns {
            while let Ok(m) = conn.inbox.try_recv() {
                if let Some((stop, why)) = conn.hear(&m, now) {
                    stops.push((url.clone(), conn.generation, stop, why));
                }
                // Keep the routing snapshot through stop_where without copying
                // every session ID for every streamed text delta.
                heard.push((m, Arc::clone(&conn.sessions), conn.generation));
            }
        }
        for (url, generation, stop, why) in stops {
            self.stop_where(&url, generation, &stop, &why, now);
        }
        heard
    }

    /// Stop each open pane `stop` names.
    fn stop_where(&mut self, url: &str, generation: u64, stop: &Stop, why: &Why, now: Instant) {
        let ids: Vec<ResourceId> = self
            .panes
            .iter()
            .filter(|(_, pane)| pane.reach.follows(url, generation))
            .filter(|(_, pane)| match stop {
                Stop::Conn => true,
                Stop::Session(session) => *session == pane.native,
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            self.stop(&id, why.clone(), now);
        }
    }
}
