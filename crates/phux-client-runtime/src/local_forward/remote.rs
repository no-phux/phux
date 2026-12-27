//! What a forward reaches.

use std::fmt;

use crate::control::forward;

/// What a forward reaches: a host as the server dials it, and a port.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Remote {
    /// `localhost`, `127.0.0.1`, `::1`, or a target the server's
    /// `[forward] allow` lists.
    pub host: String,
    /// The port there.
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

    /// How a forward to the Unix socket at `path` on the server is listed: its
    /// path, at port 0.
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
