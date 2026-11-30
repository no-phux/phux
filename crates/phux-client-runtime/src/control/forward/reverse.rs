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

/// Dial `host:port` here and carry forward `forward` through it.
///
/// A `host` that is an absolute path is a Unix socket here, and `port` is 0.
/// The forward is carried until both directions have ended. A target that
/// cannot be reached closes the forward at once, so the connection the
/// server accepted ends too.
pub async fn serve_accepted(
    client: &Client,
    forward: u64,
    host: &str,
    port: u16,
) -> Result<(), ForwardError> {
    let target = super::target_label(host, port);
    let local = match tokio::time::timeout(DIAL_DEADLINE, dial(host, port)).await {
        Ok(Ok(local)) => local,
        Ok(Err(err)) => {
            return Err(abandon(
                client,
                forward,
                format!("cannot connect to {target}: {err}"),
            ));
        }
        Err(_) => {
            let secs = DIAL_DEADLINE.as_secs();
            return Err(abandon(
                client,
                forward,
                format!("no answer from {target} within {secs} s"),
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

/// The local target a reverse forward's connection reaches.
enum Local {
    Tcp(TcpStream),
    #[cfg(unix)]
    Unix(tokio::net::UnixStream),
}

/// Close `forward`, whose target could not be reached, and say why.
fn abandon(client: &Client, forward: u64, why: String) -> ForwardError {
    // Nobody waits for the answer; after a disconnect there is none to send.
    let _ = client.with_control(|control| control.forward_close(forward));
    ForwardError::Local(why)
}

/// An absolute path is a Unix socket here; `localhost` and any
/// `NAME.localhost` (RFC 6761) are this machine's two loopback addresses,
/// never looked up; anything else resolves as usual.
async fn dial(host: &str, port: u16) -> std::io::Result<Local> {
    if host.starts_with('/') {
        return dial_unix(host).await;
    }
    if !phux_protocol::forward::is_localhost_name(host) {
        return TcpStream::connect((host, port)).await.map(Local::Tcp);
    }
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
        "Unix sockets are not served on this platform",
    ))
}
