//! One framed wire connection over UDS, QUIC or WebSocket.
//!
//! UDS and QUIC carry the same length-prefixed frames as a byte stream;
//! WebSocket carries one frame per binary message. Every error is returned,
//! never panicked, so the harness can record it as the run's failure.

use std::net::SocketAddr;
use std::path::PathBuf;

use bytes::BytesMut;
use futures_util::{SinkExt, StreamExt};
use phux_dial::{CertTrust, QuicDial, TlsClientIdentity};
use phux_protocol::caps::{
    BootstrapCapabilities, BootstrapProfile, ClientCapabilities, EngineCodec, EngineFeatureSet,
};
use phux_protocol::wire::frame::{FrameKind, MAX_FRAME_LEN};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpStream, UnixStream};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

/// Where a client dials.
#[derive(Debug, Clone)]
pub(crate) enum Transport {
    Uds(PathBuf),
    Quic {
        addr: SocketAddr,
        token: Option<Vec<u8>>,
        trust: CertTrust,
    },
    /// Plaintext loopback WebSocket; a routable `wss://` listener (TLS and
    /// bearer) is not exercised.
    Ws(SocketAddr),
}

impl Transport {
    pub(crate) const fn label(&self) -> &'static str {
        match self {
            Self::Uds(_) => "uds",
            Self::Quic { .. } => "quic",
            Self::Ws(_) => "ws",
        }
    }
}

trait Duplex: AsyncRead + AsyncWrite + Unpin {}
impl<T: AsyncRead + AsyncWrite + Unpin> Duplex for T {}

enum Io {
    Stream(Box<dyn Duplex>),
    Ws(Box<WebSocketStream<TcpStream>>),
}

/// A connected, framed link. [`Link::recv`] is cancellation safe, so it can
/// sit in a `select!` beside a timer.
pub(crate) struct Link {
    io: Io,
    rbuf: BytesMut,
    /// Keeps the QUIC endpoint's driver and connection alive.
    _quic: Option<(quinn::Endpoint, quinn::Connection)>,
}

impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Link")
    }
}

impl Link {
    pub(crate) async fn connect(transport: &Transport) -> Result<Self, String> {
        let (io, quic) = match transport {
            Transport::Uds(path) => {
                let stream = UnixStream::connect(path)
                    .await
                    .map_err(|e| format!("connect {}: {e}", path.display()))?;
                (Io::Stream(Box::new(stream)), None)
            }
            Transport::Quic { addr, token, trust } => {
                let dial = QuicDial {
                    addr: *addr,
                    alternates: Vec::new(),
                    server_name: "localhost".to_owned(),
                    token: token.clone(),
                    trust: trust.clone(),
                    inner: None,
                    // Never read PHUX_WORKLOAD_* from the environment.
                    identity: Some(TlsClientIdentity::None),
                };
                let (endpoint, conn, send, recv) = phux_dial::quic::dial(&dial)
                    .await
                    .map_err(|e| format!("QUIC dial {addr}: {e}"))?;
                let io = Io::Stream(Box::new(tokio::io::join(recv, send)));
                (io, Some((endpoint, conn)))
            }
            Transport::Ws(addr) => {
                let tcp = TcpStream::connect(addr)
                    .await
                    .map_err(|e| format!("connect ws {addr}: {e}"))?;
                let (ws, _) = tokio_tungstenite::client_async(format!("ws://{addr}/"), tcp)
                    .await
                    .map_err(|e| format!("ws upgrade {addr}: {e}"))?;
                (Io::Ws(Box::new(ws)), None)
            }
        };
        Ok(Self {
            io,
            rbuf: BytesMut::with_capacity(64 * 1024),
            _quic: quic,
        })
    }

    pub(crate) async fn send(&mut self, frame: &FrameKind) -> Result<(), String> {
        let mut buf = BytesMut::new();
        frame.encode(&mut buf);
        let sent = match &mut self.io {
            Io::Stream(s) => match s.write_all(&buf).await {
                Ok(()) => s.flush().await.map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            },
            Io::Ws(ws) => ws
                .send(Message::Binary(buf.freeze()))
                .await
                .map_err(|e| e.to_string()),
        };
        sent.map_err(|e| format!("send: {e}"))
    }

    /// The next frame and its wire type byte, or `None` at a clean EOF.
    pub(crate) async fn recv(&mut self) -> Result<Option<(u8, FrameKind)>, String> {
        match &mut self.io {
            Io::Stream(s) => loop {
                if let Some(frame) = take_frame(&mut self.rbuf)? {
                    return Ok(Some(frame));
                }
                self.rbuf.reserve(64 * 1024);
                let n = s
                    .read_buf(&mut self.rbuf)
                    .await
                    .map_err(|e| format!("recv: {e}"))?;
                if n == 0 {
                    return if self.rbuf.is_empty() {
                        Ok(None)
                    } else {
                        Err("connection closed mid-frame".to_owned())
                    };
                }
            },
            Io::Ws(ws) => loop {
                match ws.next().await {
                    Some(Ok(Message::Binary(data))) => {
                        let mut one = BytesMut::from(&data[..]);
                        return match take_frame(&mut one)? {
                            Some(frame) if one.is_empty() => Ok(Some(frame)),
                            _ => Err("WebSocket message is not exactly one frame".to_owned()),
                        };
                    }
                    Some(Ok(Message::Close(_))) | None => return Ok(None),
                    Some(Ok(_)) => {}
                    Some(Err(e)) => return Err(format!("ws recv: {e}")),
                }
            },
        }
    }

    /// HELLO offering only the native profile; require it selected.
    pub(crate) async fn hello(&mut self, name: &str) -> Result<(), String> {
        let caps =
            ClientCapabilities::new().with_bootstrap(BootstrapCapabilities::new().with_native(
                EngineCodec::LibghosttySnapshotV1,
                EngineFeatureSet::required_native(),
            ));
        self.send(&phux_server_testkit::hello(name, caps)).await?;
        match self.recv().await? {
            Some((
                _,
                FrameKind::HelloOk {
                    selected_profile: Some(BootstrapProfile::NativeState { .. }),
                    ..
                },
            )) => Ok(()),
            Some((_, other)) => Err(format!("expected native HELLO_OK, got {}", brief(&other))),
            None => Err("closed before HELLO_OK".to_owned()),
        }
    }
}

/// Split one complete length-prefixed frame off the front of `buf`.
fn take_frame(buf: &mut BytesMut) -> Result<Option<(u8, FrameKind)>, String> {
    let Some(header) = buf.get(..4) else {
        return Ok(None);
    };
    let len = u32::from_be_bytes([header[0], header[1], header[2], header[3]]);
    if len == 0 || len > MAX_FRAME_LEN {
        return Err(format!("bad frame length {len}"));
    }
    let total = 4 + len as usize;
    if buf.len() < total {
        return Ok(None);
    }
    let framed = buf.split_to(total);
    let (frame, rest) = FrameKind::decode(&framed)
        .map_err(|e| format!("undecodable frame 0x{:02x}: {e}", framed[4]))?;
    if !rest.is_empty() {
        return Err("trailing bytes after a frame".to_owned());
    }
    Ok(Some((framed[4], frame)))
}

/// A frame's `Debug`, cut short: bootstrap payloads are large.
pub(crate) fn brief(frame: &FrameKind) -> String {
    format!("{frame:?}").chars().take(200).collect()
}
