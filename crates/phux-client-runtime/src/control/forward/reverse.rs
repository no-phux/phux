//! What a reverse forward reaches on this machine, and dialing it.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

use tokio::net::TcpStream;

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
            Self::Tcp { host, port } => super::target_label(host, *port),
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
