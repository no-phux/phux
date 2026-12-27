//! Server configuration, public runtime flags, and startup errors.

use std::io;
use std::path::PathBuf;

/// Errors surfaced by [`crate::runtime::ServerRuntime`].
#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    /// The socket path cannot fit in a `sockaddr_un`, so neither a server
    /// bind nor a client connect could ever succeed on it.
    #[error("{}", phux_config::socket::path_too_long_message(.path, *.len))]
    SocketPathTooLong {
        /// The over-long socket path.
        path: PathBuf,
        /// Byte length of `path`.
        len: usize,
    },

    /// Another server appears to be live at this socket path. The path is
    /// returned so callers can present a useful diagnostic.
    #[error("socket {0} is already in use by a live server")]
    SocketBusy(PathBuf),

    /// The parent directory of the socket path could not be prepared.
    #[error("failed to prepare socket directory {path}: {source}")]
    PrepareDir {
        /// Directory that could not be created or had wrong permissions.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },

    /// An I/O error not otherwise classified.
    #[error("io error: {0}")]
    Io(#[from] io::Error),

    /// Outbound connector configuration was unsafe or malformed.
    #[error("connector: {0}")]
    Connector(#[from] crate::connector::ConnectorError),
    /// A `[policy]` mode the rest of the configuration contradicts
    /// (`docs/remote.md#who-can-connect`).
    #[error("policy: {0}")]
    Policy(#[from] crate::policy::PostureError),

    /// The `paired` posture with missing, malformed, or unsafe workload
    /// authority material (`docs/remote.md#who-can-connect`).
    #[error("policy: paired mode needs usable workload authority material: {0}")]
    PolicyMaterial(#[source] crate::workload::WorkloadError),

    /// The organization store could not be opened, read, or written; the
    /// server refuses to start rather than guess at its records.
    #[error("organization store: {0}")]
    OrgStore(#[from] crate::org_store::StoreError),

    /// The token store that authorizes bridged connector consumers could not
    /// be loaded; connectors fail closed.
    #[error("connector consumer token store {path}: {source}")]
    ConnectorTokenStore {
        /// Token-store path.
        path: PathBuf,
        /// Parse or I/O failure.
        #[source]
        source: crate::auth::AuthError,
    },
}
