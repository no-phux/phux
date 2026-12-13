//! What a forward reaches: as it is listed, and as its caller chose to dial
//! it.

use std::fmt;

use crate::control::forward;

/// What a forward reaches: a host as the server dials it, and a port.
///
/// A forward to a Unix socket there ([`super::LocalForwards::listen_unix`]) is
/// listed as the registry spells it, its path as the host with port 0
/// ([`Remote::unix`]); that spelling only names it, it never chooses what is
/// dialed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Remote {
    /// `localhost`, `127.0.0.1`, `::1`, or a target the server's
    /// `[forward] allow` lists; or the Unix socket's path.
    pub host: String,
    /// The port there; 0 for a Unix socket.
    pub port: u16,
}

impl Remote {
    /// `port` on the server's loopback, both address families.
    #[must_use]
    pub fn loopback(port: u16) -> Self {
        Self {
            host: "localhost".to_owned(),
            port,
        }
    }

    /// `port` on one specific host the server resolves/admits (for example
    /// `127.0.0.1`, `::1`, or `localhost`).
    #[must_use]
    pub fn loopback_host(host: impl Into<String>, port: u16) -> Self {
        Self {
            host: host.into(),
            port,
        }
    }

    /// How a forward to the Unix socket at `path` on the server is listed.
    #[must_use]
    pub fn unix(path: impl Into<String>) -> Self {
        Self {
            host: path.into(),
            port: 0,
        }
    }
}

impl fmt::Display for Remote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&forward::target_label(&self.host, self.port))
    }
}

/// What a forward's connections are carried to, as its own caller chose.
#[derive(Debug, Clone)]
pub(super) enum Reach {
    Tcp(Remote),
    Unix(String),
}

impl Reach {
    /// How it is listed.
    pub(super) fn listed(&self) -> Remote {
        match self {
            Self::Tcp(remote) => remote.clone(),
            Self::Unix(path) => Remote::unix(path.clone()),
        }
    }
}
