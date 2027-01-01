//! TCP port forwarding over the phux connection
//! (`features_ext.FORWARD_TCP`, `docs/ssh.md#forwarding-a-port`).
//!
//! A client asks the server to dial a TCP port with `FORWARD_OPEN`
//! (answered with `CommandValue::ForwardOpened`, the forward's id), pulls
//! what the target sends with repeated `FORWARD_READ`s (each answered with
//! `CommandValue::ForwardChunk`), pushes bytes to it with `FORWARD_WRITE`
//! (answered once the server has written them), and ends it with
//! `FORWARD_CLOSE`. `FORWARD_OPEN_UNIX` (`features_ext2.FORWARD_UNIX`) opens
//! a forward to a Unix socket the server's `[forward] allow` lists, carried
//! the same way. ssh-agent forwarding (`features_ext.FORWARD_AGENT`)
//! is brokered messages instead: a client offers its agent with
//! `AGENT_OFFER`, receives each request as an `agent_request` event whose
//! envelope names the pane it seems to come from, and answers with
//! `AGENT_REPLY`. The decoder enforces every bound here with
//! [`DecodeError::ForwardLimitExceeded`](crate::wire::DecodeError::ForwardLimitExceeded).
//!
//! The server's contract: `FORWARD_OPEN` answers once connected, within
//! 10 s. A read returns what the target sent, else the first bytes within
//! 20 s, else nothing with `eof` false; `eof` closes only the target's side.
//! A write is acknowledged after the server wrote it all (the backpressure);
//! a write after `fin` is `INVALID_COMMAND`. One read and one write per
//! forward are in flight at a time (`RESOURCE_EXHAUSTED` otherwise), which
//! keeps bytes in order. A connection holds at most 32 forwards. A forward
//! untouched for a minute after its dial, or idle for five, is closed, so a
//! client keeps a read waiting to hold a quiet connection open. Ids are never
//! reused within a server process: a stale id is `NOT_FOUND`. A target
//! outside loopback and `[forward] allow` is `PERMISSION_DENIED`; a failed or
//! reset dial is `UNAVAILABLE` and ends the forward.
//!
//! The server is also the registry of forwards' listeners
//! (`features_ext2.FORWARD_REGISTRY`), each a [`ForwardListener`]. With
//! `FORWARD_LISTEN` (reverse, like `ssh -R`) the server listens on its own
//! loopback; each connection it accepts becomes a forward on the listening
//! connection, announced to it with a `forward_accepted` event, which the
//! client serves by dialing its own target and pumping the forward with
//! `FORWARD_READ` and `FORWARD_WRITE` as above. With `FORWARD_ANNOUNCE` a
//! client declares a listener it runs itself (`-L`), so others can see it.
//! `FORWARD_LIST` lists every listener on the server, and `FORWARD_STOP`
//! ends one: a server listener stops accepting (its open forwards go on
//! until they end, but one not yet announced is closed); either way the
//! owner is sent `forward_stopped`, which waits for room in its mailbox
//! rather than being dropped, and a client that announced the listener stops
//! listening. A listener binds only a port nobody else holds. A listener ends
//! with its connection; a client listens or announces again after a
//! reconnect, except the listeners that were stopped.
//! A connection holds at most [`MAX_FORWARD_LISTENERS_PER_CONNECTION`]
//! listeners and a server [`MAX_FORWARD_LISTENERS`]; a connection already
//! holding 32 forwards closes what its listeners accept.

use serde::{Deserialize, Serialize};

/// The most bytes one `FORWARD_READ` may ask for and one `FORWARD_WRITE`
/// may carry, and so the largest [`ForwardChunk`].
pub const MAX_FORWARD_CHUNK_BYTES: usize = 256 * 1024;
/// Most bytes of a `FORWARD_OPEN` address: one DNS name.
pub const MAX_FORWARD_ADDR_BYTES: usize = 253;
/// Most bytes of a `FORWARD_OPEN_UNIX` path, beyond what any platform's
/// socket address holds.
pub const MAX_FORWARD_UNIX_PATH_BYTES: usize = 255;

/// One step of a forward (`Command::Forward`); each has its own command tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForwardOp {
    /// `FORWARD_OPEN`: dial `addr:port` from the server.
    Open {
        /// `localhost`, `127.0.0.1`, `::1`, or the host of a target the
        /// server's `[forward] allow` lists. Never resolved for the client.
        addr: String,
        /// The TCP port.
        port: u16,
    },
    /// `FORWARD_OPEN_UNIX`: connect to the Unix socket at `path` on the
    /// server (`features_ext2.FORWARD_UNIX`). Only a path the server's
    /// `[forward] allow` lists, spelled exactly, is reached: there is no
    /// default one, and nothing the client names is resolved or followed
    /// otherwise. Answered and carried like `FORWARD_OPEN`.
    OpenUnix {
        /// An absolute path, at most [`MAX_FORWARD_UNIX_PATH_BYTES`].
        path: String,
    },
    /// `FORWARD_READ`: the next bytes the target sent. One read per forward
    /// is in flight at a time; `max_bytes` is the client's window.
    Read {
        /// The forward `FORWARD_OPEN` named.
        id: u64,
        /// Most bytes to return, 1 to [`MAX_FORWARD_CHUNK_BYTES`].
        max_bytes: u32,
    },
    /// `FORWARD_WRITE`: send `bytes` to the target. Answered only after the
    /// server wrote them all, so the answer is the backpressure; one write
    /// per forward is in flight at a time.
    Write {
        /// The forward `FORWARD_OPEN` named.
        id: u64,
        /// At most [`MAX_FORWARD_CHUNK_BYTES`]; may be empty with `fin`.
        bytes: Vec<u8>,
        /// The client's side is done: shut down the write half after
        /// `bytes`.
        fin: bool,
    },
    /// `FORWARD_CLOSE`: end the forward and anything in flight on it.
    /// Idempotent.
    Close {
        /// The forward `FORWARD_OPEN` named.
        id: u64,
    },
    /// `FORWARD_LISTEN`: listen on the server's loopback and announce each
    /// accepted connection to this one as a forward (`forward_accepted`).
    /// Answered with the listener as registered, its bound port included.
    Listen {
        /// `listen_host` is `localhost` (both loopback families),
        /// `127.0.0.1`, or `::1`; `listen_port` 0 asks for any free port.
        /// The target is the client's own, recorded only to be listed.
        spec: ForwardSpec,
    },
    /// `FORWARD_ANNOUNCE`: register a listener this client runs itself, so
    /// `FORWARD_LIST` shows it. Answered with the listener as registered.
    Announce {
        /// Where the client listens, and the server-side target its
        /// connections reach.
        spec: ForwardSpec,
    },
    /// `FORWARD_LIST`: every listener registered on this server, from every
    /// connection, answered with [`ForwardListener`]s in id order.
    List,
    /// `FORWARD_STOP`: end listener `listener`, whichever connection holds
    /// it. Its owner is sent `forward_stopped`.
    Stop {
        /// The id `FORWARD_LISTEN` or `FORWARD_ANNOUNCE` answered with.
        listener: u64,
    },
    /// `AGENT_OFFER`: this connection serves its local ssh-agent to the
    /// server's panes until it ends (`features_ext.FORWARD_AGENT`). The
    /// newest offer on a server is the one asked; when its connection ends,
    /// the one before it is again.
    AgentOffer,
    /// `AGENT_REPLY`: the answer to one `agent_request` event.
    AgentReply {
        /// The request the event named.
        id: u64,
        /// The ssh-agent response, without its length prefix: at most
        /// [`MAX_AGENT_MESSAGE_BYTES`].
        message: Vec<u8>,
    },
}

/// The largest ssh-agent message either way, without its length prefix:
/// the bound ssh-agent itself enforces.
pub const MAX_AGENT_MESSAGE_BYTES: usize = 256 * 1024;
/// How long the server holds a pane's ssh-agent request for the offering
/// client's answer, the user's approval included.
pub const AGENT_REQUEST_SECS: u64 = 60;
/// `SSH_AGENT_FAILURE`, the whole body of a refusal.
pub const SSH_AGENT_FAILURE: u8 = 5;
/// `SSH_AGENTC_REQUEST_IDENTITIES`: list the agent's keys.
pub const SSH_AGENTC_REQUEST_IDENTITIES: u8 = 11;
/// `SSH_AGENT_IDENTITIES_ANSWER`.
pub const SSH_AGENT_IDENTITIES_ANSWER: u8 = 12;
/// `SSH_AGENTC_SIGN_REQUEST`: sign with one of the agent's keys.
pub const SSH_AGENTC_SIGN_REQUEST: u8 = 13;
/// `SSH_AGENT_SIGN_RESPONSE`.
pub const SSH_AGENT_SIGN_RESPONSE: u8 = 14;

/// The response type that answers ssh-agent `request`, or `None` when the
/// request is not one of the two that are ever forwarded.
#[must_use]
pub fn agent_answer_type(request: &[u8]) -> Option<u8> {
    match *request.first()? {
        SSH_AGENTC_REQUEST_IDENTITIES => Some(SSH_AGENT_IDENTITIES_ANSWER),
        SSH_AGENTC_SIGN_REQUEST => Some(SSH_AGENT_SIGN_RESPONSE),
        _ => None,
    }
}

/// The public key blob a `SSH_AGENTC_SIGN_REQUEST` asks to sign with.
#[must_use]
pub fn sign_request_key(request: &[u8]) -> Option<&[u8]> {
    let rest = request.strip_prefix(&[SSH_AGENTC_SIGN_REQUEST])?;
    let (len, rest) = rest.split_first_chunk::<4>()?;
    rest.get(..usize::try_from(u32::from_be_bytes(*len)).ok()?)
}

/// Whether `host` is `localhost` or a name under it (`app.localhost`).
///
/// Both sides dial such a name (RFC 6761) as this machine's two loopback
/// addresses without a lookup. DNS names ignore case and may end in the
/// root's dot, so `App.LOCALHOST.` is one too.
#[must_use]
pub fn is_localhost_name(host: &str) -> bool {
    let host = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    host == "localhost"
        || host
            .strip_suffix(".localhost")
            .is_some_and(|name| name.split('.').all(|label| !label.is_empty()))
}

/// Bytes read from a forward's target (`CommandValue::ForwardChunk`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForwardChunk {
    /// The bytes, in order. Empty with `eof: false` when the read's idle
    /// deadline passed with nothing new: read again.
    pub bytes: Vec<u8>,
    /// The target closed its side; nothing follows these bytes. Writes
    /// still work until the forward is closed.
    pub eof: bool,
}

/// Whether `op` fits the wire bounds a decoder enforces.
#[must_use]
pub fn op_fits(op: &ForwardOp) -> bool {
    match op {
        ForwardOp::Open { addr, .. } => addr.len() <= MAX_FORWARD_ADDR_BYTES,
        ForwardOp::OpenUnix { path } => path.len() <= MAX_FORWARD_UNIX_PATH_BYTES,
        ForwardOp::Read { max_bytes, .. } => {
            usize::try_from(*max_bytes).is_ok_and(|max| max <= MAX_FORWARD_CHUNK_BYTES)
        }
        ForwardOp::Write { bytes, .. } => bytes.len() <= MAX_FORWARD_CHUNK_BYTES,
        ForwardOp::Listen { spec } | ForwardOp::Announce { spec } => spec.fits(),
        ForwardOp::Close { .. }
        | ForwardOp::AgentOffer
        | ForwardOp::List
        | ForwardOp::Stop { .. } => true,
        ForwardOp::AgentReply { message, .. } => message.len() <= MAX_AGENT_MESSAGE_BYTES,
    }
}

/// Most listeners one connection registers (`FORWARD_LISTEN` and
/// `FORWARD_ANNOUNCE` together).
pub const MAX_FORWARD_LISTENERS_PER_CONNECTION: usize = 16;
/// Most listeners one server registers, and so the longest `FORWARD_LIST`.
pub const MAX_FORWARD_LISTENERS: usize = 256;
/// Most bytes of a listener's client name in `FORWARD_LIST`; the server
/// shortens a longer `HELLO` name.
pub const MAX_FORWARD_CLIENT_NAME_BYTES: usize = 255;

/// A listener and the target its connections reach, as `FORWARD_LISTEN`
/// and `FORWARD_ANNOUNCE` declare it and `FORWARD_LIST` shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForwardSpec {
    /// The address the listener listens on, on the machine that listens.
    /// At most [`MAX_FORWARD_ADDR_BYTES`].
    pub listen_host: String,
    /// Its port; in a registered listener, the port actually bound.
    pub listen_port: u16,
    /// The target's host, as the side that dials names it. At most
    /// [`MAX_FORWARD_ADDR_BYTES`].
    pub host: String,
    /// The target's port.
    pub port: u16,
}

impl ForwardSpec {
    /// Whether it names a target: a host and a port, or a Unix socket's
    /// absolute path with port 0.
    #[must_use]
    pub fn names_a_target(&self) -> bool {
        if self.host.starts_with('/') {
            self.port == 0
        } else {
            !self.host.is_empty() && self.port != 0
        }
    }

    /// Whether both addresses fit [`MAX_FORWARD_ADDR_BYTES`].
    #[must_use]
    pub const fn fits(&self) -> bool {
        self.listen_host.len() <= MAX_FORWARD_ADDR_BYTES
            && self.host.len() <= MAX_FORWARD_ADDR_BYTES
    }
}

/// Which side listens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForwardDirection {
    /// The client listens and the server dials (`-L`, `FORWARD_ANNOUNCE`).
    Local,
    /// The server listens and the client dials (`-R`, `FORWARD_LISTEN`).
    Remote,
}

impl ForwardDirection {
    /// The wire byte.
    #[must_use]
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Local => 0,
            Self::Remote => 1,
        }
    }

    /// The direction a wire byte names, if any.
    #[must_use]
    pub const fn from_u8(byte: u8) -> Option<Self> {
        match byte {
            0 => Some(Self::Local),
            1 => Some(Self::Remote),
            _ => None,
        }
    }

    /// `local` or `remote`, as `phux forward ls` prints it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Remote => "remote",
        }
    }
}

/// What a server listener's connections have carried. A client's own
/// listener has none: the server does not see which forwards it opened.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForwardTraffic {
    /// Accepted connections still open.
    pub active: u32,
    /// Bytes read from accepted connections, on their way to the target.
    pub to_target: u64,
    /// Bytes written to accepted connections, from the target.
    pub from_target: u64,
}

/// One registered listener (`CommandValue::ForwardListener`, and each entry
/// of `CommandValue::ForwardListeners`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForwardListener {
    /// Names the listener in `FORWARD_STOP` and `forward_*` events. Never
    /// reused within a server process.
    pub id: u64,
    /// Which side listens.
    pub direction: ForwardDirection,
    /// The server's id for the owning connection.
    pub client_id: u64,
    /// The owning connection's `HELLO` name, at most
    /// [`MAX_FORWARD_CLIENT_NAME_BYTES`]; empty when it gave none.
    pub client_name: String,
    /// Where it listens and what it reaches.
    pub spec: ForwardSpec,
    /// When it was registered, in Unix milliseconds.
    pub since_ms: u64,
    /// For a server listener, what its connections carried.
    pub traffic: Option<ForwardTraffic>,
}

impl ForwardListener {
    /// Whether it fits the wire bounds a decoder enforces.
    #[must_use]
    pub const fn fits(&self) -> bool {
        self.client_name.len() <= MAX_FORWARD_CLIENT_NAME_BYTES && self.spec.fits()
    }
}
