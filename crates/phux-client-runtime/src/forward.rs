//! Forwarding a port, a Unix socket or the ssh-agent
//! (`docs/ssh.md#forwarding-a-port`): its errors, what it reaches on this
//! machine, and dialing that.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

use phux_protocol::wire::frame::{ErrorCode, FrameKind};
use tokio::net::TcpStream;

/// Why a forward call has no value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ForwardError {
    /// Nothing was sent: the connection is not established.
    #[error("not connected")]
    NotConnected,
    /// Nothing was sent: the server does not advertise the feature
    /// (`FORWARD_TCP`; `FORWARD_AGENT` for the ssh-agent calls;
    /// `FORWARD_REGISTRY` for the listener calls; `FORWARD_UNIX` for a Unix
    /// socket target).
    #[error("this server does not serve that kind of forwarding")]
    Unsupported,
    /// Nothing was sent: the call exceeds the wire bounds.
    #[error("the call exceeds the FORWARD bounds")]
    Invalid,
    /// The connection ended before the answer.
    #[error("the connection ended before the server answered")]
    Disconnected,
    /// The server answered with a typed refusal.
    #[error("{message}")]
    Refused {
        /// `PERMISSION_DENIED`, `UNAVAILABLE`, `NOT_FOUND`, ...
        code: ErrorCode,
        /// Display-only detail.
        message: String,
    },
    /// The local connection failed.
    #[error("local connection: {0}")]
    Local(String),
}

/// One ssh-agent request from a pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentRequest {
    /// Names the request in its answer.
    pub id: u64,
    /// The pane it seems to come from; see
    /// [`Question::pane`](crate::agent_forward::Question::pane).
    pub pane: Option<phux_protocol::ResourceId>,
    /// The ssh-agent request, without its length prefix.
    pub message: Vec<u8>,
}

/// The ssh-agent request that `frame` carries, when it is one.
#[must_use]
pub fn request_in(frame: &FrameKind) -> Option<AgentRequest> {
    match frame {
        FrameKind::Event {
            terminal,
            event: phux_protocol::wire::frame::AgentEvent::SshAgentRequest { id, message },
            ..
        } => Some(AgentRequest {
            id: *id,
            pane: terminal.clone(),
            message: message.clone(),
        }),
        _ => None,
    }
}

/// `host:port`, with an IPv6 address bracketed; an absolute path (a Unix
/// socket) alone.
#[must_use]
pub fn target_label(host: &str, port: u16) -> String {
    // A Unix socket is its path alone.
    if host.starts_with('/') {
        return host.to_owned();
    }
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// A connection on this machine that a forward carries: TCP, or a Unix
/// socket.
pub trait LocalStream: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin {
    /// Read what has already arrived, without waiting.
    ///
    /// # Errors
    /// `WouldBlock` when nothing has, or the read failed.
    fn try_read_now(&self, buf: &mut [u8]) -> std::io::Result<usize>;
}

impl LocalStream for TcpStream {
    fn try_read_now(&self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.try_read(buf)
    }
}

#[cfg(unix)]
impl LocalStream for tokio::net::UnixStream {
    fn try_read_now(&self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.try_read(buf)
    }
}

/// What a reverse forward reaches on this machine.
///
/// It is chosen by this client alone, from what its own user asked for.
/// Never build one from anything the server sends (`FORWARD_LIST`, an
/// event): the server must not choose what this machine dials.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum LocalTarget {
    /// A TCP port: `localhost` and names under it are this machine's
    /// loopback, never looked up; any other host resolves as usual.
    Tcp {
        /// The host.
        host: String,
        /// The port.
        port: u16,
    },
    /// The Unix socket at this absolute path (Unix platforms only).
    Unix(String),
}

impl LocalTarget {
    /// How the forward registry lists it: `host` and `port`, or the path
    /// with port 0.
    #[must_use]
    pub fn listed(&self) -> (String, u16) {
        match self {
            Self::Tcp { host, port } => (host.clone(), *port),
            Self::Unix(path) => (path.clone(), 0),
        }
    }

    /// It in words: `host:port`, or the path.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Tcp { host, port } => target_label(host, *port),
            Self::Unix(path) => path.clone(),
        }
    }
}

/// A dialed local target.
#[derive(Debug)]
pub enum Local {
    /// A TCP connection.
    Tcp(TcpStream),
    /// A Unix socket's.
    #[cfg(unix)]
    Unix(tokio::net::UnixStream),
}

/// Connect to `target`.
///
/// # Errors
/// The machine's policy forbids it, or nothing answers there.
pub async fn dial(target: &LocalTarget) -> std::io::Result<Local> {
    phux_dial::network::MachinePolicy::read().transport("forward", None)?;
    match target {
        LocalTarget::Tcp { host, port } => dial_tcp(host, *port).await,
        LocalTarget::Unix(path) => dial_unix(path).await,
    }
}

/// `localhost` and any `NAME.localhost` (RFC 6761) are this machine's two
/// loopback addresses, never looked up; anything else resolves as usual.
async fn dial_tcp(host: &str, port: u16) -> std::io::Result<Local> {
    if !phux_protocol::forward::is_localhost_name(host) {
        return phux_dial::network::tcp("forward", host, port)
            .await
            .map(Local::Tcp);
    }
    let policy = phux_dial::network::MachinePolicy::read();
    policy.hostname(host)?;
    policy.address(false, Some(Ipv4Addr::LOCALHOST.into()))?;
    policy.address(false, Some(Ipv6Addr::LOCALHOST.into()))?;
    let v6 = SocketAddr::from((Ipv6Addr::LOCALHOST, port));
    match TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await {
        Ok(stream) => Ok(Local::Tcp(stream)),
        Err(v4) => TcpStream::connect(v6).await.map(Local::Tcp).map_err(|_| v4),
    }
}

#[cfg(unix)]
async fn dial_unix(path: &str) -> std::io::Result<Local> {
    tokio::net::UnixStream::connect(path).await.map(Local::Unix)
}

#[cfg(not(unix))]
async fn dial_unix(_path: &str) -> std::io::Result<Local> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "Unix sockets are not available on this platform",
    ))
}
