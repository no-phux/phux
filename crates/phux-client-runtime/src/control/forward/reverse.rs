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

/// Dial `host:port` here and carry forward `forward` through it until both
/// directions have ended. A target that cannot be reached closes the
/// forward at once, so the connection the server accepted ends too.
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
    // Small interactive writes should not wait on Nagle.
    let _ = local.set_nodelay(true);
    relay(client, forward, local).await
}

/// Close `forward`, whose target could not be reached, and say why.
fn abandon(client: &Client, forward: u64, why: String) -> ForwardError {
    // Nobody waits for the answer; after a disconnect there is none to send.
    let _ = client.with_control(|control| control.forward_close(forward));
    ForwardError::Local(why)
}

/// `localhost` and any `NAME.localhost` (RFC 6761) are this machine's two
/// loopback addresses, never looked up; anything else resolves as usual.
async fn dial(host: &str, port: u16) -> std::io::Result<TcpStream> {
    if !phux_protocol::forward::is_localhost_name(host) {
        return TcpStream::connect((host, port)).await;
    }
    let v6 = SocketAddr::from((Ipv6Addr::LOCALHOST, port));
    match TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await {
        Ok(stream) => Ok(stream),
        Err(v4) => TcpStream::connect(v6).await.map_err(|_| v4),
    }
}
