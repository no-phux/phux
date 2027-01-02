//! Direct connections between devices, dialed by public key.
//!
//! A relay that both sides know lets them find each other and carries their
//! bytes until a direct way through their networks is found, and again when
//! that breaks. This is blood-p2p's endpoint; here are its sockets, its clock
//! and a thread to run on.
//!
//! **Nothing here is trusted with a session.** The way is encrypted with
//! X25519, which a quantum computer could open later. phux runs its own
//! post-quantum TLS inside each stream, as it does through a relay.

#![deny(missing_docs)]
#![deny(rustdoc::private_intra_doc_links)]

mod driver;
mod ffi;
mod stream;
mod wire;

use std::fmt;
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{Mutex, mpsc, oneshot, watch};
use tokio_tungstenite::WebSocketStream;

use crate::driver::{Command, Hold};
pub use crate::stream::{Reset, Stream};

/// The id of the computer whose Ed25519 public key is `key`. Who stored a
/// computer's key can dial it by this.
#[must_use]
pub fn id_of(key: &[u8; 32]) -> [u8; 32] {
    use sha2::Digest as _;
    /// The name of the algorithm in blood-p2p's ids.
    const ED25519: u8 = 1;
    let mut hash = sha2::Sha256::new();
    hash.update(b"blood-p2p.v2.peer-id\0");
    hash.update([ED25519]);
    hash.update(key);
    hash.finalize().into()
}

/// What a WebSocket to a relay runs over.
pub trait RelayIo: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> RelayIo for T {}

/// An open WebSocket to a relay.
pub type RelaySocket = WebSocketStream<Box<dyn RelayIo>>;

/// A future that [`Network`] gives back.
pub type Asked<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// How the endpoint gets to a relay. TLS, proxies and what an administrator
/// allows are the caller's.
pub trait Network: Send + Sync + 'static {
    /// Open the WebSocket at `url`.
    fn relay<'a>(&'a self, url: &'a str) -> Asked<'a, io::Result<RelaySocket>>;
    /// Where the relay at `url` says how this computer looks from outside
    /// (STUN), or `None` to do without.
    fn stun<'a>(&'a self, url: &'a str) -> Asked<'a, Option<SocketAddr>>;
}

/// What an endpoint is made with.
#[derive(Clone)]
pub struct Config {
    /// The private key. The id that others dial follows from it.
    pub secret: [u8; 32],
    /// What both sides call the thing they speak: printable, with no spaces.
    pub protocol: String,
    /// Whether others may connect.
    pub accepts: bool,
    /// The relays, as `wss://` addresses. The first that answers is used.
    pub relays: Vec<String>,
    /// The one address to bind, or `None` for any, in both families.
    pub bind: Option<SocketAddr>,
    /// The way to the relays.
    pub network: Arc<dyn Network>,
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("protocol", &self.protocol)
            .field("accepts", &self.accepts)
            .field("relays", &self.relays)
            .field("bind", &self.bind)
            .finish_non_exhaustive()
    }
}

/// Why there is no endpoint or no connection.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// The endpoint could not start.
    #[error("the endpoint could not start: {0}")]
    Start(String),
    /// The peer was not reached in time, or is not there.
    #[error("the other computer was not reached")]
    Unreachable,
    /// Who answered has another key than the one that was dialed.
    #[error("another computer answered")]
    WrongPeer,
    /// The endpoint has ended.
    #[error("the endpoint has ended")]
    Ended,
}

/// How the relay is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Relay {
    /// Not there yet, or trying again.
    Away,
    /// Others can find this computer there.
    Ready(String),
    /// It refused this computer for good.
    Refused(String),
}

/// A computer that others can dial, or that dials others.
#[derive(Debug, Clone)]
pub struct Endpoint {
    id: [u8; 32],
    driver: mpsc::UnboundedSender<Command>,
    accepted: Arc<Mutex<mpsc::Receiver<Stream>>>,
    relay: watch::Receiver<Relay>,
}

impl Endpoint {
    /// Bind the sockets and start.
    ///
    /// # Errors
    ///
    /// [`Error::Start`] when no socket can be bound, no thread started, or a
    /// relay's address can't be used.
    pub async fn start(config: Config) -> Result<Self, Error> {
        let (driver, commands) = mpsc::unbounded_channel();
        let (opened, accepted) = mpsc::channel(driver::PENDING);
        let (status, relay) = watch::channel(Relay::Away);
        let (started, start) = oneshot::channel();
        // It lets go of its own sender when everybody else has.
        let itself = driver.downgrade();
        std::thread::Builder::new()
            .name("phux-p2p".to_owned())
            .spawn(move || driver::run(config, commands, itself, opened, status, started))
            .map_err(|error| Error::Start(error.to_string()))?;
        let id = start.await.map_err(|_| Error::Ended)??;
        Ok(Self {
            id,
            driver,
            accepted: Arc::new(Mutex::new(accepted)),
            relay,
        })
    }

    /// The id that others dial. It is a hash of the public key.
    #[must_use]
    pub const fn id(&self) -> [u8; 32] {
        self.id
    }

    /// How the relay is doing, now and after each change.
    #[must_use]
    pub fn relay(&self) -> watch::Receiver<Relay> {
        self.relay.clone()
    }

    /// The next stream that somebody opened, or `None` once the endpoint ended.
    /// Who that is has shown only a key: admit nobody on that alone.
    pub async fn accept(&self) -> Option<Stream> {
        self.accepted.lock().await.recv().await
    }

    /// Connect to `peer`. A connection that is there already is shared.
    ///
    /// # Errors
    ///
    /// See [`Error`].
    pub async fn connect(&self, peer: [u8; 32], timeout: Duration) -> Result<Connection, Error> {
        let (reply, answer) = oneshot::channel();
        self.driver
            .send(Command::Dial {
                peer,
                timeout,
                reply,
            })
            .map_err(|_| Error::Ended)?;
        let hold = answer.await.map_err(|_| Error::Ended)??;
        Ok(Connection {
            hold,
            driver: self.driver.clone(),
        })
    }

    /// End every connection, tell the peers, and stop.
    pub async fn close(&self) {
        let (reply, done) = oneshot::channel();
        if self.driver.send(Command::End { reply }).is_ok() {
            let _ = done.await;
        }
    }
}

/// A connection to one computer. It ends when this, its clones and its streams
/// are all gone.
#[derive(Debug, Clone)]
pub struct Connection {
    hold: Arc<Hold>,
    driver: mpsc::UnboundedSender<Command>,
}

impl Connection {
    /// Open a stream. The peer learns of it with the first byte.
    ///
    /// # Errors
    ///
    /// [`Error::Ended`] when the connection is gone.
    pub async fn open(&self) -> Result<Stream, Error> {
        let (reply, answer) = oneshot::channel();
        self.driver
            .send(Command::Open {
                hold: Arc::clone(&self.hold),
                reply,
            })
            .map_err(|_| Error::Ended)?;
        answer.await.map_err(|_| Error::Ended)?
    }

    /// Whether it goes straight to the peer and not through a relay.
    #[must_use]
    pub fn is_direct(&self) -> bool {
        self.hold.path().is_direct()
    }

    /// The time there and back on the way in use, once it was measured.
    #[must_use]
    pub fn rtt(&self) -> Option<Duration> {
        self.hold.path().rtt
    }
}
