//! A negotiated connection to a phux server: a facade over the client
//! runtime's one-shot [`Session`] (ADR-0171).
//!
//! The runtime owns the transport: dial, `HELLO`, framing, send
//! budgets, corking, QUIC per-Terminal streams, and the classification of
//! every failure. This type keeps the API the verbs, MCP, and the TUI call,
//! and turns a `SessionError` into an [`AttachError`] with nothing more
//! than a variant-for-variant conversion.

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

pub use phux_client_runtime::session::{
    Answer, Dial, METADATA_WINDOW, NegotiatedBootstrap, NoServer, Refusal, Reply,
};
use phux_client_runtime::session::{Session, control_caps};
pub use phux_dial::CertTrust;
pub use phux_dial::quic::QuicDial;
pub use phux_dial::ws::WsDial;
use phux_protocol::caps::ClientCapabilities;
use phux_protocol::wire::frame::{Command, FrameKind, Scope, SpawnResult};
#[cfg(any(test, feature = "testkit"))]
use tokio::net::UnixStream;

use super::outcome::AttachError;
use super::reply_deadline;
pub use super::reply_deadline::{install_deadline, installed as installed_deadline};

/// A connection that has completed `HELLO` negotiation.
///
/// # The COMMAND interleave contract
///
/// The protocol lets the server emit other frames before a `COMMAND_RESULT`, and it
/// does so on paths a client cannot avoid: `ATTACH_RESOURCE` pushes the
/// bootstrap transcript before its ack, a federation hub pushes one
/// uncorrelated `ERROR` per unreachable satellite before a `GET_STATE`
/// reply, and any subscription on the connection can fan events in first.
/// Those frames are never re-sent, so use [`Connection::request`] (and its
/// typed siblings), which return them with the answer. Raw
/// [`Connection::send`] + [`Connection::recv`] is only for a full-duplex loop
/// that routes every frame kind.
#[derive(Debug)]
pub struct Connection {
    session: Session,
    /// Who answers, for a timeout message: the socket path, host, or URL.
    peer: String,
    /// Bound on each request/response exchange; `None` waits forever.
    reply_deadline: Option<Duration>,
}

/// Product token a headless `phux` verb sends (`send-keys`, `paste`, `run`,
/// and the other one-shot commands).
pub(crate) const CLI_CLIENT_PRODUCT: &str = "phux-cli";

// One process is one product. Headless verbs use the default below. The MCP
// adapter installs [`MCP_CLIENT_PRODUCT`] before it serves, because
// its tools call [`Connection::connect`] inside this crate.
static INSTALLED_CLIENT_NAME: Mutex<Option<String>> = Mutex::new(None);

/// `{product}/{version}` for `HELLO.client_name`.
///
/// `product` is a token with no `/`. The version is this crate's package
/// version, which tracks the phux release. Split on the last `/` to separate
/// them; that is the same parse `phux-client/<version>` used.
#[must_use]
pub(crate) fn product_client_name(product: &str) -> String {
    format!("{product}/{}", env!("CARGO_PKG_VERSION"))
}

/// The `HELLO.client_name` [`Connection::connect`] and [`Connection::connect_dial`] send.
pub(crate) fn default_client_name() -> String {
    INSTALLED_CLIENT_NAME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
        .unwrap_or_else(|| product_client_name(CLI_CLIENT_PRODUCT))
}

/// Whether a 1.x server answers there.
///
/// Over QUIC one hangs up before its refusal of a 2.0 client is out, so it is
/// asked in its own words. Nowhere else: another way may ask the person to sign
/// in once more.
pub async fn is_old(dial: &Dial, name: &str, within: Duration) -> bool {
    if !matches!(dial.transport_name(), "quic" | "iroh") {
        return false;
    }
    let asks = Box::pin(Session::connect(dial, name.to_owned(), control_caps()));
    matches!(tokio::time::timeout(within, asks).await, Ok(Ok(_)))
}

impl Connection {
    /// Open the UDS at `socket` and negotiate the control-plane profile
    /// (L3 included, for metadata requests).
    ///
    /// # Errors
    ///
    /// Connect failures, or handshake errors when the server refuses or does
    /// not acknowledge `HELLO`.
    pub async fn connect(socket: &Path) -> Result<Self, AttachError> {
        Self::connect_dial(&Dial::uds(socket)).await
    }

    /// Connect over `dial` and negotiate the control-plane profile.
    pub(crate) async fn connect_dial(dial: &Dial) -> Result<Self, AttachError> {
        Self::connect_dial_with_hello(dial, default_client_name(), control_caps()).await
    }

    /// Connect over `dial` and negotiate with the supplied client profile.
    /// A development build refuses the production Unix socket.
    pub(crate) async fn connect_dial_with_hello(
        dial: &Dial,
        client_name: String,
        client_caps: ClientCapabilities,
    ) -> Result<Self, AttachError> {
        // The dial keeps its own bound and classification (an unanswered
        // host is `Unreachable`, which the remote attach repairs by starting
        // the server); the deadline covers the HELLO wait that follows.
        let peer = reply_deadline::peer_label(dial);
        let deadline = reply_deadline::installed();
        let mut session = Session::dial(dial).await?;
        reply_deadline::bounded(
            deadline,
            || format!("connecting to the phux server at {peer}"),
            Box::pin(session.negotiate(client_name, client_caps)),
        )
        .await?;
        Ok(Self {
            session,
            peer,
            reply_deadline: deadline,
        })
    }

    /// Bound each later request/response exchange on this connection by
    /// `deadline` (`None` waits forever), replacing the installed one. For a
    /// long-lived stream after its handshake, or a caller with its own,
    /// longer budget. After a timeout the connection is out of step; drop it.
    pub(crate) const fn set_reply_deadline(&mut self, deadline: Option<Duration>) {
        self.reply_deadline = deadline;
    }

    /// Raise this connection's reply bound to at least `at_least`.
    ///
    /// An unbounded connection stays unbounded. A shorter installed bound,
    /// such as the CLI's `PHUX_TIMEOUT`, is extended so a share change feed
    /// can wait out its own deadline.
    pub(crate) fn cover_reply_deadline(&mut self, at_least: Duration) {
        if self
            .reply_deadline
            .is_some_and(|current| current < at_least)
        {
            self.reply_deadline = Some(at_least);
        }
    }

    /// An unnegotiated connection over an already-connected [`UnixStream`]:
    /// the in-process test seam.
    #[cfg(any(test, feature = "testkit"))]
    #[must_use]
    pub(crate) fn from_stream(stream: UnixStream) -> Self {
        Self {
            session: Session::from_stream(stream),
            peer: "the test stream".to_owned(),
            reply_deadline: None,
        }
    }

    /// The server's pid, from the UDS peer credentials (an OS fact, not a wire
    /// exchange). `None` on remote transports or when the platform omits it.
    #[must_use]
    pub(crate) const fn peer_pid(&self) -> Option<i32> {
        self.session.peer_pid()
    }

    /// Close cleanly: finish every Terminal stream, and on QUIC send
    /// `CONNECTION_CLOSE` and wait for its delivery, so the server reaps the
    /// consumer at once.
    pub(crate) async fn shutdown(self) {
        self.session.shutdown().await;
    }

    /// What `HELLO_OK` selected; `None` only on the `from_stream` test seam.
    #[must_use]
    pub(crate) fn negotiated_bootstrap(&self) -> Option<NegotiatedBootstrap> {
        self.session.negotiated_bootstrap()
    }

    /// Encode `frame` and write it to the server.
    ///
    /// # Errors
    ///
    /// The write failure; under QUIC multistream also a Terminal frame for a
    /// Terminal that was never bound.
    pub(crate) async fn send(&mut self, frame: &FrameKind) -> Result<(), AttachError> {
        Ok(self.session.send(frame).await?)
    }

    /// Read the next frame from the server (see [`Session::recv`]).
    ///
    /// # Errors
    ///
    /// [`AttachError::Disconnected`] on a clean close; transport, framing,
    /// and decode failures otherwise.
    pub async fn recv(&mut self) -> Result<FrameKind, AttachError> {
        Ok(self.session.recv().await?)
    }

    /// Send one `COMMAND` and wait for its reply, keeping every frame the
    /// server interleaved ahead of it (see [`Session::request`]).
    ///
    /// # Errors
    ///
    /// Transport and decode failures; a server that closes without replying
    /// is [`AttachError::Disconnected`].
    pub(crate) async fn request(
        &mut self,
        request_id: u32,
        command: Command,
    ) -> Result<Reply, AttachError> {
        reply_deadline::reply(
            self.reply_deadline,
            &self.peer,
            Box::pin(self.session.request(request_id, command)),
        )
        .await
    }

    /// The extended server features `HELLO_OK` negotiated; empty before the
    /// handshake.
    #[must_use]
    pub(crate) fn server_features_ext(&self) -> phux_protocol::caps::ServerFeatureExtSet {
        self.negotiated_bootstrap().map_or_else(
            phux_protocol::caps::ServerFeatureExtSet::new,
            |negotiated| negotiated.server_features_ext,
        )
    }

    /// The third-word server features `HELLO_OK` negotiated; empty before the
    /// handshake.
    #[must_use]
    pub(crate) fn server_features_ext2(&self) -> phux_protocol::caps::ServerFeatureExt2Set {
        self.negotiated_bootstrap().map_or_else(
            phux_protocol::caps::ServerFeatureExt2Set::new,
            |negotiated| negotiated.server_features_ext2,
        )
    }

    /// Send one `GET_METADATA` and wait for its `METADATA_VALUE`. A refusal
    /// is an `Err` answer, distinct from an unset key (`Ok(None)`).
    pub(crate) async fn request_metadata(
        &mut self,
        request_id: u32,
        scope: Scope,
        key: String,
    ) -> Result<Reply<Answer<Option<Vec<u8>>>>, AttachError> {
        reply_deadline::reply(
            self.reply_deadline,
            &self.peer,
            Box::pin(self.session.request_metadata(request_id, scope, key)),
        )
        .await
    }

    /// One `GET_METADATA` per `(scope, key)`, pipelined [`METADATA_WINDOW`]
    /// at a time; answers come back in `reads` order.
    ///
    /// # Errors
    ///
    /// Transport and decode failures; a server that closes before answering
    /// every read is [`AttachError::Disconnected`].
    pub(crate) async fn request_metadata_many(
        &mut self,
        first_request_id: u32,
        reads: Vec<(Scope, String)>,
    ) -> Result<Reply<Vec<Answer<Option<Vec<u8>>>>>, AttachError> {
        reply_deadline::reply(
            self.reply_deadline,
            &self.peer,
            Box::pin(self.session.request_metadata_many(first_request_id, reads)),
        )
        .await
    }

    /// Send one `SPAWN_RESOURCE` and wait for its `RESOURCE_SPAWNED`.
    ///
    /// # Errors
    ///
    /// [`AttachError::Protocol`] when `frame` is not a `SPAWN_RESOURCE`;
    /// otherwise transport and decode failures.
    pub(crate) async fn request_spawn(
        &mut self,
        frame: &FrameKind,
    ) -> Result<Reply<Answer<SpawnResult>>, AttachError> {
        reply_deadline::reply(
            self.reply_deadline,
            &self.peer,
            Box::pin(self.session.request_spawn(frame)),
        )
        .await
    }
}
