//! ssh-agent forwarding (`docs/ssh.md#ssh-agent`), for a server of either
//! line.
//!
//! The server serves an owner-only `SSH_AUTH_SOCK` but holds no key: list and
//! sign requests go to the client that offered its agent last; everything else
//! gets `SSH_AGENT_FAILURE`. Each request names the pane it seems to come
//! from, and one no client answered becomes that pane's note.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use phux_config::socket::DEFAULT_SOCKET;
use phux_protocol::forward::{
    AGENT_REQUEST_SECS, MAX_AGENT_MESSAGE_BYTES, SSH_AGENT_FAILURE, agent_answer_type,
    sign_request_key,
};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{Semaphore, oneshot};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::audit::{self, AuditActor, Kind, Outcome};

/// Requests waiting on the offering client at once; one more is refused.
pub(crate) const MAX_PENDING: usize = 64;
/// Connections to the broker socket served at once; one more is closed.
// ponytail: a pane process that parks 64 idle connections starves the
// others on this server; add an idle deadline per connection if that is
// ever seen.
const MAX_CONNECTIONS: usize = 64;
/// How long a pane's request waits for the offering client.
const REQUEST_DEADLINE: Duration = Duration::from_secs(AGENT_REQUEST_SECS);
/// At most one unanswered-request note per pane this often: a background
/// `git fetch` must not repeat it every minute.
const NOTE_GAP: Duration = Duration::from_secs(300);

/// Where a client that serves its agent is asked.
pub(crate) trait Offers {
    type Client: Copy + Eq;
    type Pane: Clone + Eq + Hash;

    fn client(&self) -> Self::Client;
    /// Its connection ended.
    fn is_gone(&self) -> bool;
    /// Pass a request on, without waiting.
    fn ask(&self, id: u64, pane: Option<Self::Pane>, message: Vec<u8>) -> Result<(), &'static str>;
}

/// A server that brokers requests. Its broker lives in its state, so each step
/// is one lock.
pub(crate) trait Brokers: Clone + 'static {
    type Offer: Offers;

    fn broker<R>(&self, step: impl FnOnce(&mut Broker<Self::Offer>) -> R) -> R;
    /// The pane process `pid` runs in.
    fn pane_of(&self, pid: i32) -> Option<Pane<Self>>;
    /// Tell those who watch `pane`, if it is still there and
    /// [`Broker::note_due`], that a request from it went unanswered.
    fn note(&self, pane: &Pane<Self>, title: &str, body: String);
    /// Who that client is, its number and what it calls itself, for the audit log.
    fn who(&self, client: Client<Self>) -> (AuditActor, u64, Option<String>);
}

type Client<S> = <<S as Brokers>::Offer as Offers>::Client;
type Pane<S> = <<S as Brokers>::Offer as Offers>::Pane;

/// One pane request waiting on `client`'s reply.
#[derive(Debug)]
struct Pending<C> {
    client: C,
    answer: oneshot::Sender<Vec<u8>>,
}

/// A server's ssh-agent broker: its socket, the clients serving, and the
/// requests in flight.
#[derive(Debug)]
pub(crate) struct Broker<O: Offers> {
    /// `Some` exactly when forwarding is on.
    pub(crate) socket: Option<PathBuf>,
    /// Oldest first, each connection once: the last one answers.
    offers: Vec<O>,
    pending: HashMap<u64, Pending<O::Client>>,
    /// When each pane was last told a request went unanswered.
    noted: HashMap<O::Pane, Instant>,
    /// Never reused within a server process.
    last_id: u64,
}

impl<O: Offers> Default for Broker<O> {
    fn default() -> Self {
        Self {
            socket: None,
            offers: Vec::new(),
            pending: HashMap::new(),
            noted: HashMap::new(),
            last_id: 0,
        }
    }
}

impl<O: Offers> Broker<O> {
    /// A client now serves its agent. The newest offer wins: an earlier
    /// client keeps the requests it was already sent and gets no new one
    /// until the newer ones leave.
    pub(crate) fn offer(&mut self, offer: O) {
        self.offers.retain(|old| old.client() != offer.client());
        self.offers.push(offer);
    }

    /// What `client` offered.
    #[cfg(feature = "line2")]
    pub(crate) fn offer_of(&self, client: O::Client) -> Option<&O> {
        self.offers.iter().find(|offer| offer.client() == client)
    }

    /// Hand `message` from `pane` to the newest offering client; its reply
    /// resolves `answer`.
    fn deliver(
        &mut self,
        pane: Option<O::Pane>,
        message: Vec<u8>,
        answer: oneshot::Sender<Vec<u8>>,
    ) -> Result<(u64, O::Client), &'static str> {
        self.offers.retain(|offer| !offer.is_gone());
        let offer = self.offers.last().ok_or("no client offers an agent")?;
        if self.pending.len() >= MAX_PENDING {
            return Err("too many requests are waiting");
        }
        self.last_id += 1;
        let id = self.last_id;
        offer.ask(id, pane, message)?;
        let client = offer.client();
        self.pending.insert(id, Pending { client, answer });
        Ok((id, client))
    }

    /// `client` answers request `id`; false when no such request waits on
    /// that client (answered, timed out, or another client's).
    pub(crate) fn reply(&mut self, client: O::Client, id: u64, message: Vec<u8>) -> bool {
        match self.pending.entry(id) {
            Entry::Occupied(waiting) if waiting.get().client == client => {
                // The pane may have given up; its answer then goes nowhere.
                let _ = waiting.remove().answer.send(message);
                true
            }
            _ => false,
        }
    }

    /// `client`'s connection ended: its offer goes, and every request
    /// waiting on it fails now (dropping `answer` wakes the pane's side).
    pub(crate) fn withdraw(&mut self, client: O::Client) {
        self.offers.retain(|offer| offer.client() != client);
        self.pending.retain(|_, waiting| waiting.client != client);
    }

    /// Whether `pane` is due a note now; records that it got one.
    pub(crate) fn note_due(&mut self, pane: &O::Pane) -> bool {
        self.noted.retain(|_, at| at.elapsed() < NOTE_GAP);
        match self.noted.entry(pane.clone()) {
            Entry::Occupied(_) => false,
            Entry::Vacant(due) => {
                due.insert(Instant::now());
                true
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn waiting(&self) -> usize {
        self.pending.len()
    }
}

/// The broker socket for the server listening at `server_socket`: beside
/// it, in the server's runtime directory.
fn socket_path_for(server_socket: &Path) -> PathBuf {
    let mut name = server_socket
        .file_name()
        .map_or_else(|| DEFAULT_SOCKET.into(), std::ffi::OsStr::to_os_string);
    name.push(".ssh-agent");
    server_socket.with_file_name(name)
}

/// Bind the broker socket beside `server_socket` and serve it until `root` is
/// cancelled. A bind failure leaves forwarding off for this run.
pub(crate) fn start(server: &impl Brokers, server_socket: &Path, root: &CancellationToken) {
    let path = socket_path_for(server_socket);
    let listener = match bind(&path) {
        Ok(listener) => listener,
        Err(err) => {
            warn!(path = %path.display(), %err, "ssh-agent forwarding is off: cannot bind its socket");
            return;
        }
    };
    info!(path = %path.display(), "brokering ssh-agent requests");
    server.broker(|broker| broker.socket = Some(path.clone()));
    let (server, root) = (server.clone(), root.clone());
    tokio::task::spawn_local(async move {
        root.run_until_cancelled(accept(server, listener)).await;
        let _ = std::fs::remove_file(&path);
    });
}

async fn accept(server: impl Brokers, listener: UnixListener) {
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(err) => {
                warn!(%err, "ssh-agent broker accept failed");
                continue;
            }
        };
        // Over the limit the connection is dropped: ssh reads the end.
        let Ok(slot) = Arc::clone(&slots).try_acquire_owned() else {
            continue;
        };
        let server = server.clone();
        tokio::task::spawn_local(async move {
            serve(&server, stream, REQUEST_DEADLINE).await;
            drop(slot);
        });
    }
}

/// Bind `path` owner-only. Whatever sits there is a previous run's: this
/// process holds the server socket the name derives from.
fn bind(path: &Path) -> Result<UnixListener, crate::ServerError> {
    match std::fs::remove_file(path) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err.into()),
        _ => {}
    }
    let listener = UnixListener::bind(path)?;
    crate::runtime::connections::socket::secure_socket_file(path)?;
    Ok(listener)
}

/// Serve one ssh-agent connection: length-prefixed requests, one answer
/// each, in order. A zero or over-long length ends the connection, since
/// the stream cannot be resynchronized.
pub(crate) async fn serve(server: &impl Brokers, mut stream: UnixStream, deadline: Duration) {
    let pid = stream.peer_cred().ok().and_then(|peer| peer.pid());
    let pane = pid.and_then(|pid| server.pane_of(pid));
    loop {
        let Ok(len) = stream.read_u32().await else {
            return;
        };
        let len = usize::try_from(len).unwrap_or(usize::MAX);
        let reply = if len == 0 || len > MAX_AGENT_MESSAGE_BYTES {
            None
        } else {
            let mut message = vec![0; len];
            if stream.read_exact(&mut message).await.is_err() {
                return;
            }
            Some(ask(server, pane.clone(), message, deadline).await)
        };
        let body = reply.as_deref().unwrap_or(&[SSH_AGENT_FAILURE]);
        let mut framed = u32::try_from(body.len())
            .unwrap_or(1)
            .to_be_bytes()
            .to_vec();
        framed.extend_from_slice(body);
        if stream.write_all(&framed).await.is_err() || reply.is_none() {
            return;
        }
    }
}

/// Tell the clients watching `pane` that a request from it went unanswered and
/// why.
fn note_unanswered<S: Brokers>(server: &S, pane: &Pane<S>, reason: &str) {
    let host = nix::unistd::gethostname()
        .ok()
        .and_then(|name| name.into_string().ok())
        .unwrap_or_default();
    let body = format!("A process here on {host} asked for an ssh key, but {reason}.");
    server.note(pane, "ssh key request not answered", body);
}

/// Keep a record that `client` now serves its agent.
pub(crate) fn offered<S: Brokers>(server: &S, client: Client<S>) {
    if !audit::enabled() {
        return;
    }
    let (actor, number, name) = server.who(client);
    let detail = json!({"client": number, "name": name, "request": null, "reason": null});
    let kind = Kind::ForwardAgentOffer;
    audit::emit(kind, actor, "AGENT_OFFER", None, Outcome::Allowed, detail);
}

/// Keep a record of a signature that was asked for, with the key's
/// fingerprint: `client` was asked, if any was there, and the server says no
/// when there was none.
fn signed<S: Brokers>(
    server: &S,
    client: Option<Client<S>>,
    key: String,
    result: Result<(), &'static str>,
    request: Option<u64>,
) {
    if !audit::enabled() {
        return;
    }
    let who = client.map(|client| server.who(client));
    let (actor, number, name) = who.map_or_else(
        || (AuditActor::server(), None, None),
        |(actor, number, name)| (actor, Some(number), name),
    );
    let detail =
        json!({"client": number, "name": name, "request": request, "reason": result.err()});
    let outcome = match result {
        Ok(()) => Outcome::Allowed,
        Err(_) => Outcome::Denied,
    };
    let kind = Kind::ForwardAgentSign;
    audit::emit(kind, actor, "AGENT_SIGN", Some(key), outcome, detail);
}

/// Forgets a request however its wait ends.
struct Unwait<'a, S: Brokers>(&'a S, u64);

impl<S: Brokers> Drop for Unwait<'_, S> {
    fn drop(&mut self) {
        self.0.broker(|broker| broker.pending.remove(&self.1));
    }
}

/// The answer to one request from `pane`: the offering client's, when the
/// request is a list or a sign and the answer is of the matching type
/// within `deadline`; `SSH_AGENT_FAILURE` otherwise.
pub(crate) async fn ask<S: Brokers>(
    server: &S,
    pane: Option<Pane<S>>,
    message: Vec<u8>,
    deadline: Duration,
) -> Vec<u8> {
    let failure = || vec![SSH_AGENT_FAILURE];
    // Add, remove, lock, and every other request stop here.
    let Some(expected) = agent_answer_type(&message) else {
        return failure();
    };
    // Only a signature is recorded; a listing reveals no more than
    // `ssh-add -L` does.
    let key = sign_request_key(&message).map(fingerprint);
    let record = |client, result, request| {
        if let Some(key) = key {
            signed(server, client, key, result, request);
        }
    };
    let (answer, answered) = oneshot::channel();
    let delivered = server.broker(|broker| broker.deliver(pane.clone(), message, answer));
    let unanswered = |reason| {
        if let Some(pane) = &pane {
            note_unanswered(server, pane, reason);
        }
        reason
    };
    let (id, client) = match delivered {
        Ok(delivered) => delivered,
        Err(reason) => {
            record(None, Err(unanswered(reason)), None);
            return failure();
        }
    };
    let unwait = Unwait(server, id);
    let (reply, result) = match tokio::time::timeout(deadline, answered).await {
        Ok(Ok(reply)) if reply.first() == Some(&expected) => (reply, Ok(())),
        Ok(Ok(_)) => (failure(), Err("the offering client refused")),
        Ok(Err(_)) => (
            failure(),
            Err(unanswered("the offering client disconnected")),
        ),
        Err(_) => (
            failure(),
            Err(unanswered("the offering client did not answer in time")),
        ),
    };
    drop(unwait);
    record(Some(client), result, Some(id));
    reply
}

/// A key's fingerprint as `ssh-add -l` prints it.
pub(crate) fn fingerprint(key: &[u8]) -> String {
    use base64::Engine as _;
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(key);
    format!(
        "SHA256:{}",
        base64::engine::general_purpose::STANDARD_NO_PAD.encode(digest)
    )
}
