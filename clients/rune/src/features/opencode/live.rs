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

use self::conn::{Conn, open};
use super::why::Why;

pub(super) mod catalog;
pub(super) mod conn;
mod drain;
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
/// How long an already-authorized connection stays warm after switching away
/// on the same healthy Phux connection & server incarnation (read-only while
/// hidden; write lane and native input are revoked immediately).
pub(super) const WARM_GRACE: Duration = Duration::from_secs(30);
/// Maximum offscreen sessions kept warm simultaneously on one connection.
const MAX_WARM_PANES: usize = 4;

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
    /// Temporarily hidden on the same healthy Phux connection: bound to its
    /// exact original connection `generation` until `until`, with write access
    /// revoked. A replacement connection on the same URL never promotes it.
    Warm {
        url: String,
        generation: u64,
        until: Instant,
    },
}

impl Reach {
    fn receipt_url(&self) -> Option<&str> {
        match self {
            Self::Open { url } | Self::Rechecking { url, .. } | Self::Warm { url, .. } => Some(url),
            _ => None,
        }
    }

    fn follows(&self, url: &str, generation: u64) -> bool {
        match self {
            Self::Open { url: open } => open == url,
            Self::Rechecking {
                url: open,
                generation: old,
            }
            | Self::Warm {
                url: open,
                generation: old,
                ..
            } => open == url && *old == generation,
            _ => false,
        }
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
#[derive(Default)]
pub(crate) struct Live {
    /// The phux client the answers came through; another one starts over.
    client: Option<Weak<Client>>,
    /// The server incarnation (`HELLO` server id) on [`Self::client`].
    server: Option<Vec<u8>>,
    panes: HashMap<ResourceId, Pane>,
    /// Open connections, by the URL they reach from here.
    conns: HashMap<String, Conn>,
    /// Per-pane ask slots (`ask_id`, sender, receiver). Removing one pane
    /// immediately drops its receiver and zeroizes any queued credential even
    /// while another pane still awaits its own answer.
    asks: HashMap<ResourceId, (u64, Sender<Answer>, Receiver<Answer>)>,
    /// `(resource_id, native_id)` pairs that received a real authorized
    /// endpoint on this Phux connection, so cached transcripts never leak to
    /// unauthorized or satellite panes that happen to share a native id.
    ever_authorized: HashSet<(ResourceId, String)>,
    next_ask: u64,
    /// Monotonic local generation per opened `Conn`.
    next_conn: u64,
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
    /// session): a warm pane promotes back to open immediately, a hidden open
    /// pane parks warm for [`WARM_GRACE`], and a new one is asked for now.
    #[cfg(test)]
    pub(super) fn show(&mut self, shown: &[(ResourceId, String)], now: Instant) -> bool {
        self.sync_shown(shown, |_, _| true, now, true).0
    }

    /// Like [`Self::show`], returning any receipt-only messages and retiring
    /// sessions harvested from connections actually dropped in the same step.
    pub(super) fn show_with_topology(
        &mut self,
        shown: &[(ResourceId, String)],
        listed: impl Fn(&ResourceId, &str) -> bool,
        now: Instant,
    ) -> (bool, Vec<Delivery>, HashSet<String>) {
        self.sync_shown(shown, listed, now, true)
    }

    /// Drop each connection no pane follows a session on.
    pub(super) fn prune(&mut self) {
        let panes = &self.panes;
        self.conns.retain(|url, conn| {
            let generation = conn.generation;
            let follows = |pane: &Pane| pane.reach.follows(url, generation);
            if !panes.values().any(follows) {
                return false;
            }
            let session_followed = |session: &String| {
                panes
                    .values()
                    .any(|pane| follows(pane) && &pane.native == session)
            };
            if !conn.sessions.iter().all(session_followed) {
                Arc::make_mut(&mut conn.sessions).retain(session_followed);
            }
            // Lookups can retire independently of the followed sessions.
            conn.prune_session_state();
            true
        });
    }

    /// The panes due an ask at `now`, each marked asked under a fresh
    /// number; a connection with an open visible pane whose stream has been
    /// down a while asks again for each of its open panes. Warm-only
    /// connections do not consume rechecks while hidden.
    pub(super) fn due(&mut self, now: Instant) -> Vec<(ResourceId, u64)> {
        let rechecked: HashMap<String, u64> = {
            let panes = &self.panes;
            self.conns
                .iter_mut()
                .filter(|(url, conn)| {
                    conn.recheck.is_some_and(|at| at <= now)
                        && panes.values().any(|pane| {
                            matches!(
                                &pane.reach,
                                Reach::Open { url: open } if open.as_str() == url.as_str()
                            )
                        })
                })
                .map(|(url, conn)| {
                    conn.recheck = None;
                    conn.rechecks += 1;
                    (url.clone(), conn.generation)
                })
                .collect()
        };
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
            let (tx, rx) = channel();
            self.asks.insert(id.clone(), (self.next_ask, tx, rx));
            asks.push((id.clone(), self.next_ask));
        }
        asks
    }

    /// A sender for one ask's answer. Stale asks drop immediately without
    /// touching any channel.
    pub(super) fn answerer(
        &self,
        id: ResourceId,
        ask: u64,
    ) -> impl FnOnce(Result<EndpointAnswer, EndpointError>) + Send + 'static {
        let sender = self
            .asks
            .get(&id)
            .filter(|(current, _, _)| *current == ask)
            .map(|(_, tx, _)| tx.clone());
        move |result| {
            if let Some(sender) = sender {
                let _ = sender.send(Answer { id, ask, result });
            }
        }
    }

    /// The answers that came in for panes still waiting on them.
    pub(super) fn answers(&self) -> Vec<Answer> {
        self.asks
            .values()
            .flat_map(|(expected, _, rx)| {
                rx.try_iter().filter(move |answer| answer.ask == *expected)
            })
            .collect()
    }

    /// Pane `id` can't connect, for `why`: asked again after a backoff
    /// when that may help. A hidden `Warm` pane that fails is dropped rather
    /// than parked in `Due` offscreen.
    pub(super) fn stop(&mut self, id: &ResourceId, why: Why, now: Instant) {
        self.finish_ask(id);
        let Some(pane) = self.panes.get_mut(id) else {
            return;
        };
        if matches!(pane.reach, Reach::Warm { .. }) {
            self.panes.remove(id);
            self.prune();
            return;
        }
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
        pane.reach = Reach::Open { url: url.clone() };
        self.ever_authorized.insert((id.clone(), native.clone()));
        let kept = self
            .conns
            .get(&url)
            .is_some_and(|conn| conn.secret == target.secret);
        if !kept {
            let sessions: HashSet<String> = self
                .panes
                .values()
                .filter_map(|pane| match &pane.reach {
                    Reach::Open { url: open } if open == &url => Some(pane.native.clone()),
                    _ => None,
                })
                .collect();
            self.next_conn += 1;
            let mut conn = open(self.next_conn, target, sessions.clone(), &waker);
            for session in &sessions {
                conn.ask(session);
            }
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
        self.asks.remove(id);
    }

    /// When the next ask, warm expiry, or visible read retry is due, for the
    /// window's next wake. Warm-only connections wake only for their expiry,
    /// never spinning on hidden stream rechecks or read retries.
    pub(super) fn next(&self, now: Instant) -> Option<Duration> {
        let panes = self.panes.values().filter_map(|pane| match &pane.reach {
            Reach::Due { at, .. } | Reach::Warm { until: at, .. } => Some(*at),
            _ => None,
        });
        let conns = self.conns.iter().filter_map(|(url, conn)| {
            let at = conn
                .recheck
                .into_iter()
                .chain(conn.next_read_retry())
                .min()?;
            self.panes
                .values()
                .any(|pane| matches!(&pane.reach, Reach::Open { url: open } if open == url))
                .then_some(at)
        });
        panes
            .chain(conns)
            .min()
            .map(|at| at.saturating_duration_since(now))
    }

    /// Whether pane `id` is currently rechecking endpoint authorization.
    pub(super) fn rechecking(&self, id: &ResourceId) -> bool {
        matches!(
            self.panes.get(id).map(|p| &p.reach),
            Some(Reach::Rechecking { .. })
        )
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
            Reach::Open { url } | Reach::Warm { url, .. } => {
                Seen::Open(self.conns.get(url).map_or(Stream::Connecting, |c| c.stream))
            }
        })
    }

    /// Where pane `id` writes to its session: the connection it follows
    /// the session on. Only a pane whose endpoint the phux server handed
    /// out has one, so a window without input on the session never writes.
    pub(super) fn writer(&self, id: &ResourceId) -> Option<(&conn::Lane<Write>, u64)> {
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
}
