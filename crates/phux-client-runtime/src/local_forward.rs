//! Ports of the server's machine, served on this one
//! (`docs/ssh.md#forwarding-a-port`): what is forwarded, which local port it
//! may take, and binding that.

use std::net::SocketAddr;

mod bind;
pub mod link;
mod remote;

pub use self::bind::bind_loopback;
pub use self::link::LoopbackLink;
pub use self::remote::Remote;
use crate::forward::ForwardError;

/// One running forward.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forward {
    /// Where it listens here. A loopback forward also listens on `[::1]` at
    /// the same port when it can.
    pub local: SocketAddr,
    /// What it reaches on the server's machine.
    pub remote: Remote,
}

/// Which local port a loopback forward may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Port {
    /// The remote's own number when nothing here serves it, else another.
    Prefer,
    /// Only the remote's own number: a sign-in comes back to exactly it.
    Same,
}

/// Why nothing listens here for a forward.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EnsureError {
    /// Not connected, or the server does not serve `FORWARD_TCP`.
    #[error(transparent)]
    Forward(#[from] ForwardError),
    /// [`Port::Same`], and a program here already serves that port.
    #[error("port {0} is in use on this machine")]
    PortTaken(u16),
    /// Nothing here could listen.
    #[error("cannot listen on this machine: {0}")]
    Listen(String),
}
