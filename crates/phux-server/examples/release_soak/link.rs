//! One framed wire connection over UDS, QUIC (direct or through the relay)
//! or WebSocket, and the transports a run dials.
//!
//! UDS and QUIC carry the same length-prefixed frames as a byte stream;
//! WebSocket carries one frame per binary message. Every error is returned,
//! never panicked, so the harness can record it as the run's failure.

use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use bytes::BytesMut;
use futures_util::{SinkExt, StreamExt};
use phux_dial::quic::{DialedStream, InnerTls};
use phux_dial::ws::WsDial;
use phux_dial::{CertTrust, QuicDial, TlsClientIdentity};
use phux_protocol::caps::{
    BootstrapCapabilities, BootstrapProfile, ClientCapabilities, EngineCodec, EngineFeatureSet,
};
use phux_protocol::wire::frame::{FrameKind, MAX_FRAME_LEN};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio_tungstenite::tungstenite::Message;

use crate::RunConfig;
use crate::serve::{self, Announce, ServerChild};

/// Where a client dials.
#[derive(Debug, Clone)]
pub(crate) enum Transport {
    Uds(PathBuf),
    /// Direct QUIC, or a relay route when the plan carries `inner`.
    Quic(Box<QuicDial>),
    /// `wss://` (TLS and a bearer on the upgrade), or in the loopback posture
    /// plaintext `ws://` with neither.
    Ws(WsDial),
}

impl Transport {
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::Uds(_) => "uds",
            Self::Quic(d) if d.inner.is_some() => "relay",
            Self::Quic(_) => "quic",
            Self::Ws(d) if d.url.starts_with("ws://") => "ws",
            Self::Ws(_) => "wss",
        }
    }
}

/// A QUIC plan that presents no client certificate and never reads
/// `PHUX_WORKLOAD_*` from the environment.
fn quic(addr: SocketAddr, name: &str, token: Option<Vec<u8>>, trust: CertTrust) -> QuicDial {
    QuicDial {
        addr,
        alternates: Vec::new(),
        server_name: name.to_owned(),
        token,
        trust,
        inner: None,
        identity: Some(TlsClientIdentity::None),
    }
}

/// Start the local server, or plan the dial to a remote one.
pub(crate) fn reach_server(
    cfg: &RunConfig,
    runtime_dir: &Path,
) -> Result<(Option<ServerChild>, Vec<Transport>), String> {
    let Some(remote) = &cfg.connect else {
        let dir = fs::canonicalize(runtime_dir).map_err(|e| e.to_string())?;
        let log = cfg.artifacts.join("server.stderr.log");
        let child = serve::spawn_local(&dir, cfg.rate, cfg.loopback, &log)?;
        let transports = local(&child.announce)?;
        return Ok((Some(child), transports));
    };
    let token =
        phux_dial::quic::parse_token_hex(&remote.token).map_err(|e| format!("--token: {e}"))?;
    let trust = remote
        .pin
        .clone()
        .map_or(CertTrust::SkipVerify, CertTrust::Pinned);
    let dial = quic(remote.addr, "localhost", Some(token), trust);
    Ok((None, vec![Transport::Quic(Box::new(dial))]))
}

/// Every transport the local server announced: UDS, QUIC, `wss://` and the
/// relay route, each remote one with the bearer and a pinned certificate.
/// In the loopback posture no route offers the bearer, and the WebSocket is
/// plaintext `ws://`.
/// A missing one fails setup rather than shrinking the run.
fn local(a: &Announce) -> Result<Vec<Transport>, String> {
    let missing = |what: &str| format!("the local server announced no {what}");
    let hex = a.token.clone().ok_or_else(|| missing("bearer"))?;
    let token = phux_dial::quic::parse_token_hex(&hex).map_err(|e| e.to_string())?;
    // The loopback posture takes no bearer on its own listeners: one sent
    // anyway reads as a stateful frame before HELLO. A relayed consumer is
    // never local, so the relay route always offers it.
    let direct = (!a.loopback).then(|| token.clone());
    let pin = CertTrust::Pinned(a.pin.clone());
    let quic_addr = a.quic.ok_or_else(|| missing("QUIC listener"))?;
    let ws = a.ws.ok_or_else(|| missing("WebSocket listener"))?;
    let relay = a.relay.as_ref().ok_or_else(|| missing("relay route"))?;
    let relay_pin = CertTrust::Pinned(relay.pin.clone());
    let mut routed = quic(relay.addr, serve::ROUTE, Some(token), relay_pin);
    // The relay terminates only the outer TLS; the session runs end to end
    // with the server inside the relayed stream, pinning its certificate.
    routed.inner = Some(InnerTls {
        trust: pin.clone(),
        identity: TlsClientIdentity::None,
        server_name: serve::ROUTE.to_owned(),
    });
    Ok(vec![
        Transport::Uds(a.socket.clone()),
        Transport::Quic(Box::new(quic(quic_addr, "localhost", direct, pin.clone()))),
        Transport::Ws(if a.loopback {
            WsDial {
                url: format!("ws://{ws}/"),
                token: None,
                trust: CertTrust::SkipVerify,
                tls_server_name: None,
                identity: Some(TlsClientIdentity::None),
            }
        } else {
            WsDial {
                url: format!("wss://{ws}/"),
                token: Some(hex),
                trust: pin,
                tls_server_name: Some("localhost".to_owned()),
                identity: Some(TlsClientIdentity::None),
            }
        }),
        Transport::Quic(Box::new(routed)),
    ])
}

trait Duplex: AsyncRead + AsyncWrite + Unpin {}
impl<T: AsyncRead + AsyncWrite + Unpin> Duplex for T {}

enum Io {
    Stream(Box<dyn Duplex>),
    Ws(Box<phux_dial::ws::Ws>),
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
            Transport::Quic(dial) => {
                let (endpoint, conn, stream) = phux_dial::quic::dial_stream(dial)
                    .await
                    .map_err(|e| format!("QUIC dial {}: {e}", dial.addr))?;
                let io: Box<dyn Duplex> = match stream {
                    DialedStream::Plain { send, recv } => Box::new(tokio::io::join(recv, send)),
                    DialedStream::Inner(stream) => stream,
                };
                (Io::Stream(io), Some((endpoint, conn)))
            }
            Transport::Ws(dial) => {
                let ws = phux_dial::ws::dial(dial)
                    .await
                    .map_err(|e| format!("dial {}: {e}", dial.url))?;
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
        match sent {
            Ok(()) => Ok(()),
            Err(e) => Err(format!("send: {e}{}", self.last_word().await)),
        }
    }

    /// After a failed send: the last frame the server sent before it
    /// closed, if any, so a dropped connection names its reason.
    async fn last_word(&mut self) -> String {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(500);
        let mut last = None;
        while let Ok(Ok(Some((_, frame)))) = tokio::time::timeout_at(deadline, self.recv()).await {
            last = Some(frame);
        }
        last.map_or_else(String::new, |f| {
            format!(" (server's last frame: {})", brief(&f))
        })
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
