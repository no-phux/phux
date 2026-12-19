//! Common checks for transports with different DNS and peer visibility.
use std::io;
use std::net::SocketAddr;

pub use phux_config::machine_policy::MachinePolicy;
use tokio::net::TcpStream;

use crate::DialError;

/// Bind a client socket of the destination's address family only after
/// checking the candidate, including alternate and enrollment addresses.
pub(crate) fn client_endpoint(addr: SocketAddr) -> Result<quinn::Endpoint, DialError> {
    let policy = MachinePolicy::read();
    policy.transport("quic", None).map_err(DialError::Io)?;
    policy
        .address(false, Some(addr.ip()))
        .map_err(DialError::Io)?;
    let bind = if addr.is_ipv6() {
        SocketAddr::from(([0_u16; 8], 0))
    } else {
        SocketAddr::from(([0; 4], 0))
    };
    quinn::Endpoint::client(bind)
        .map_err(|err| DialError::Connect(format!("bind QUIC client socket: {err}")))
}

pub(crate) fn relay(dial: &crate::QuicDial) -> Result<(), DialError> {
    let policy = MachinePolicy::read();
    for addr in std::iter::once(&dial.addr).chain(&dial.alternates) {
        policy.relay(*addr).map_err(DialError::Io)?;
    }
    Ok(())
}

/// SSH may rewrite any alias with `HostName`, `ProxyJump` or `ProxyCommand`.
/// Fail closed if policy needs the actual destination.
///
/// # Errors
/// Reports the machine policy key that blocks external SSH.
pub fn ssh() -> io::Result<()> {
    MachinePolicy::read().opaque("ssh", false)
}

/// Resolve once, check every address, then use exactly those addresses.
///
/// # Errors
/// Returns policy, resolution and connect errors before any application data.
pub async fn tcp(transport: &str, host: &str, port: u16) -> io::Result<TcpStream> {
    let policy = MachinePolicy::read();
    policy.transport(transport, None)?;
    policy.hostname(host)?;
    let addresses: Vec<_> = tokio::net::lookup_host((host, port)).await?.collect();
    for addr in &addresses {
        policy.address(false, Some(addr.ip()))?;
    }
    TcpStream::connect(&addresses[..]).await
}
