//! Serving a reverse forward's connection: the server accepted it on its
//! listener ([`super::ListenerEvent::Accepted`]); this side dials its own
//! target and pumps the forward with [`super::relay`].

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use tokio::net::TcpStream;

use super::{ForwardError, relay};
use crate::runtime::Client;

/// The whole of one dial to the local target, both loopback families
/// included: the server's own dial deadline.
const DIAL_DEADLINE: Duration = Duration::from_secs(10);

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

/// Dial `target` here and carry forward `forward` through it.
///
/// The forward is carried until both directions have ended. A target that
/// cannot be reached closes the forward at once, so the connection the
/// server accepted ends too.
pub async fn serve_accepted(
    client: &Client,
    forward: u64,
    target: &LocalTarget,
) -> Result<(), ForwardError> {
    let label = target.label();
    let local = match tokio::time::timeout(DIAL_DEADLINE, dial(target)).await {
        Ok(Ok(local)) => local,
        Ok(Err(err)) => {
            return Err(abandon(
                client,
                forward,
                format!("cannot connect to {label}: {err}"),
            ));
        }
        Err(_) => {
            let secs = DIAL_DEADLINE.as_secs();
            return Err(abandon(
                client,
                forward,
                format!("no answer from {label} within {secs} s"),
            ));
        }
    };
    match local {
        Local::Tcp(local) => {
            // Small interactive writes should not wait on Nagle.
            let _ = local.set_nodelay(true);
            relay(client, forward, local).await
        }
        #[cfg(unix)]
        Local::Unix(local) => relay(client, forward, local).await,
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

/// Close `forward`, whose target could not be reached, and say why.
fn abandon(client: &Client, forward: u64, why: String) -> ForwardError {
    // Nobody waits for the answer; after a disconnect there is none to send.
    let _ = client.with_control(|control| control.forward_close(forward));
    ForwardError::Local(why)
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
