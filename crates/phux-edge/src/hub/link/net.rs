//! The network link transport and its connection handles.

use super::{AbortOnDrop, Arc, Mutex, SatelliteHost, info};

/// The production `LinkTransport`: `phux-dial` QUIC/WS plus SSH-stdio.
#[derive(Debug, Clone)]
pub struct NetLinkTransport {
    /// Program for SSH dials: `ssh`, or `$PHUX_SSH`.
    pub(super) ssh_program: std::ffi::OsString,
    /// Where `inbound://` satellites' connections arrive (ADR-0182).
    pub(super) adopter: crate::hub::adopt::SatelliteAdopter,
}

impl NetLinkTransport {
    /// Build the production transport dialing SSH satellites with
    /// `ssh_program` (`ssh`, or `$PHUX_SSH` via the server's
    /// [`crate::runtime::ServerEnv`]) and adopting inbound ones from
    /// `adopter`.
    #[must_use]
    pub const fn new(
        ssh_program: std::ffi::OsString,
        adopter: crate::hub::adopt::SatelliteAdopter,
    ) -> Self {
        Self {
            ssh_program,
            adopter,
        }
    }
}

/// An established production link.
#[derive(Debug)]
pub enum NetLinkConn {
    /// QUIC connection plus bidi stream, length-prefixed like UDS.
    Quic {
        /// Owns the UDP socket + I/O driver; must outlive the connection.
        _endpoint: quinn::Endpoint,
        /// The established connection, kept for a clean close.
        _connection: quinn::Connection,
        /// Says why it ended.
        ended: phux_dial::quic::Ended,
        /// Opened bidi send half (auth preamble already written).
        send: quinn::SendStream,
        /// Opened bidi recv half.
        recv: quinn::RecvStream,
        /// Cancel-safe reassembly buffer.
        buf: bytes::BytesMut,
    },
    /// WebSocket connection: one binary message is one complete frame.
    Ws {
        /// The established stream.
        ws: Box<phux_dial::ws::Ws>,
        /// Last inbound activity, feeding the WS idle limit.
        last_inbound: std::time::Instant,
    },
    /// SSH-stdio child whose stdin/stdout carry the UDS framing verbatim;
    /// `kill_on_drop` reaps it on teardown.
    Ssh {
        /// The spawned ssh process; its exit is the link-loss signal.
        child: tokio::process::Child,
        /// Bridged write half — frames land on the remote server's UDS.
        stdin: tokio::process::ChildStdin,
        /// Bridged read half — the satellite's frames, length-prefixed.
        stdout: tokio::process::ChildStdout,
        /// Continuous stderr drainer. An unread fd 2 would fill its pipe and
        /// stall stdout on the shared SSH channel; keeps a bounded tail for
        /// the loss reason.
        stderr_reader: AbortOnDrop<Vec<u8>>,
        /// Cancel-safe reassembly buffer.
        buf: bytes::BytesMut,
    },
}

/// What comes in on a link.
#[derive(Debug)]
pub enum NetLinkReader {
    /// From [`NetLinkConn::Quic`].
    Quic {
        /// Outlives the connection.
        _endpoint: quinn::Endpoint,
        /// Says why it ended.
        ended: phux_dial::quic::Ended,
        /// What is read.
        recv: quinn::RecvStream,
        /// A frame that is not whole yet.
        buf: bytes::BytesMut,
    },
    /// From [`NetLinkConn::Ws`].
    Ws {
        /// What is read.
        stream: futures_util::stream::SplitStream<phux_dial::ws::Ws>,
        /// When something last came.
        last_inbound: Arc<Mutex<std::time::Instant>>,
    },
    /// From [`NetLinkConn::Ssh`].
    Ssh {
        /// The ssh that carries it.
        child: tokio::process::Child,
        /// What is read.
        stdout: tokio::process::ChildStdout,
        /// Keeps the end of what ssh says.
        stderr_reader: AbortOnDrop<Vec<u8>>,
        /// A frame that is not whole yet.
        buf: bytes::BytesMut,
    },
}

/// What goes out on a link.
#[derive(Debug)]
pub enum NetLinkWriter {
    /// From [`NetLinkConn::Quic`].
    Quic {
        /// Stays open as long as this.
        _connection: quinn::Connection,
        /// What is written.
        send: quinn::SendStream,
    },
    /// From [`NetLinkConn::Ws`].
    Ws {
        /// What is written.
        sink: futures_util::stream::SplitSink<
            phux_dial::ws::Ws,
            tokio_tungstenite::tungstenite::Message,
        >,
        /// When something last came.
        last_inbound: Arc<Mutex<std::time::Instant>>,
    },
    /// From [`NetLinkConn::Ssh`].
    Ssh {
        /// What is written.
        stdin: tokio::process::ChildStdin,
    },
}

impl NetLinkTransport {
    /// Take `host`'s next inbound connection and open the link's stream on
    /// it: the hub is the phux client, so it opens the stream and sends HELLO
    /// first (ADR-0182).
    pub(super) async fn adopt_inbound(&self, host: &SatelliteHost) -> Result<NetLinkConn, String> {
        let adopted = self
            .adopter
            .next(host)
            .await
            .ok_or_else(|| "the inbound satellite is no longer accepted".to_owned())?;
        info!(
            satellite = %host,
            credential = %adopted.credential,
            "adopting the satellite's inbound connection as its link"
        );
        Self::stream_on(adopted).await
    }

    /// One more stream on the connection that `host` has here.
    pub(super) async fn open_inbound(&self, host: &SatelliteHost) -> Result<NetLinkConn, String> {
        let adopted = self.adopter.current(host);
        let adopted = adopted.ok_or_else(|| "it has not connected to this computer".to_owned())?;
        Self::stream_on(adopted).await
    }

    async fn stream_on(adopted: crate::hub::adopt::Adopted) -> Result<NetLinkConn, String> {
        let (send, recv) = adopted
            .connection
            .open_bi()
            .await
            .map_err(|err| format!("open a stream to the inbound satellite: {err}"))?;
        Ok(NetLinkConn::Quic {
            _endpoint: adopted.endpoint,
            ended: phux_dial::quic::Ended::of(&adopted.connection),
            _connection: adopted.connection,
            send,
            recv,
            buf: bytes::BytesMut::with_capacity(8192),
        })
    }
}
