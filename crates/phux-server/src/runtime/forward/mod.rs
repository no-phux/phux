//! TCP port forwarding (`FORWARD_*`, behind `features_ext.FORWARD_TCP`;
//! `docs/ssh.md#forwarding-a-port`). Loopback by default; every command but
//! `FORWARD_LIST` is `INPUT`. Each is admitted on the dispatcher; an open,
//! read, or write then runs on its own task, so a slow dial or parked read
//! delays nothing else; a write answers after `write_all`, which is the
//! client's backpressure. The listener registry (`-R`, and announced `-L`
//! listeners) is in [`registry`] and server listeners in [`listen`].

pub(crate) mod agent;
pub(crate) mod listen;
pub(crate) mod registry;
mod slots;
pub(crate) mod stream;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod unix_tests;

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

use phux_protocol::wire::frame::{CommandResult, ErrorCode};
use tokio::io::AsyncReadExt;
use tokio::net::{TcpStream, UnixStream};

use stream::Stream;

/// Where an admitted open dials.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// This machine's loopback, or an allow-listed address: tried in order.
    Addrs(Vec<SocketAddr>),
    /// An allow-listed `host:port` the server's own configuration names.
    Name(String),
    /// An allow-listed Unix socket, spelled as the configuration spells it.
    Unix(String),
}

/// The dial for the Unix socket at `path`, or the refusal: only an absolute
/// path `allow` spells out exactly. There is no default one, and the path is
/// compared as text, so nothing the client names is resolved or followed.
pub(crate) fn unix_target(path: &str, allow: &[String]) -> Result<Target, CommandResult> {
    if !path.starts_with('/') {
        return Err(CommandResult::error(
            ErrorCode::InvalidCommand,
            "a Unix socket forward names an absolute path",
        ));
    }
    if !allow.iter().any(|listed| listed == path) {
        return Err(CommandResult::error(
            ErrorCode::PermissionDenied,
            format!(
                "{path} is not a Unix socket this server's `[forward] allow` lists: phux reaches \
                 only the socket paths that list spells out"
            ),
        ));
    }
    Ok(Target::Unix(path.to_owned()))
}

/// The dial for `addr:port`, or the refusal. Nothing the client names is
/// ever looked up: `localhost` and any `NAME.localhost` (RFC 6761) are this
/// machine's two loopback addresses, and any other name must be one
/// `allow` spells out.
pub(crate) fn target(addr: &str, port: u16, allow: &[String]) -> Result<Target, CommandResult> {
    if let Err(err) = phux_config::machine_policy::MachinePolicy::read().hostname(addr) {
        return Err(CommandResult::error(
            ErrorCode::Unavailable,
            err.to_string(),
        ));
    }
    if port == 0 {
        return Err(CommandResult::error(
            ErrorCode::InvalidCommand,
            "a forward needs a port",
        ));
    }
    let v4 = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let v6 = SocketAddr::from((Ipv6Addr::LOCALHOST, port));
    match addr {
        _ if phux_protocol::forward::is_localhost_name(addr) => {
            return Ok(Target::Addrs(vec![v4, v6]));
        }
        "127.0.0.1" => return Ok(Target::Addrs(vec![v4])),
        "::1" => return Ok(Target::Addrs(vec![v6])),
        _ => {}
    }
    let literal = literal(addr, port);
    if !allow.contains(&literal) {
        return Err(CommandResult::error(
            ErrorCode::PermissionDenied,
            format!(
                "{literal} is not on this server's loopback: phux forwards only to localhost, \
                 127.0.0.1, or ::1 unless the server's `[forward] allow` lists the target"
            ),
        ));
    }
    Ok(literal
        .parse()
        .map_or(Target::Name(literal), |addr| Target::Addrs(vec![addr])))
}

/// `host:port`, with an IPv6 address bracketed, as `allow` spells a target.
pub(crate) fn literal(addr: &str, port: u16) -> String {
    if addr.contains(':') {
        format!("[{addr}]:{port}")
    } else {
        format!("{addr}:{port}")
    }
}

pub(crate) async fn connect(target: Target) -> std::io::Result<Stream> {
    let policy = phux_config::machine_policy::MachinePolicy::read();
    policy.transport("forward", None)?;
    match target {
        Target::Name(name) => {
            let (host, port) = name
                .rsplit_once(':')
                .ok_or(std::io::ErrorKind::InvalidInput)?;
            let port = port.parse().map_err(|_| std::io::ErrorKind::InvalidInput)?;
            phux_dial::network::tcp("forward", host, port)
                .await
                .map(Stream::from)
        }
        Target::Unix(path) => UnixStream::connect(path).await.map(Stream::from),
        Target::Addrs(addrs) => {
            let mut last = None;
            for addr in addrs {
                policy.address(false, Some(addr.ip()))?;
                match TcpStream::connect(addr).await {
                    Ok(stream) => return Ok(stream.into()),
                    Err(err) => last = Some(err),
                }
            }
            Err(last.unwrap_or_else(|| std::io::ErrorKind::AddrNotAvailable.into()))
        }
    }
}
