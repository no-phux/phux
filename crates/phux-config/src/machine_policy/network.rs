use super::{MachinePolicy, PolicyFile, Store};
use std::{io, path::PathBuf};

/// Executable selected exclusively by a trusted machine-policy source.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct NetworkPlugin {
    /// Administrator-controlled absolute path.
    pub path: PathBuf,
    /// Literal arguments; no shell expansion.
    #[serde(default)]
    pub args: Vec<String>,
    /// Optional hex digest of the executable.
    pub sha256: Option<String>,
}

impl PolicyFile {
    pub(super) fn validate_routes(&self) -> Result<(), &'static str> {
        self.network.validate()?;
        for route in [&self.ws_dial_plugin, &self.ws_listen_plugin]
            .into_iter()
            .flatten()
        {
            if !route.path.is_absolute() {
                return Err("network plugin path must be absolute");
            }
            if route
                .sha256
                .as_ref()
                .is_some_and(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                return Err("network plugin sha256 must be 64 hex digits");
            }
        }
        Ok(())
    }
}

impl MachinePolicy {
    /// Select the actual listener and prevent a service or retry probe
    /// from binding a managed or denied address directly.
    ///
    /// # Errors
    /// Returns the machine restriction or a conflicting provider selection.
    pub fn listener(
        &self,
        transport: phux_protocol::wire::RemoteListenerTransport,
        addr: std::net::SocketAddr,
    ) -> io::Result<Option<&NetworkPlugin>> {
        self.overlay_address(addr.ip())?;
        if transport == phux_protocol::wire::RemoteListenerTransport::Wss {
            return self.ws_plugin(true);
        }
        self.transport("quic", None)?;
        Ok(None)
    }

    /// Select a managed WebSocket route.
    ///
    /// # Errors
    /// A remote lock or inconsistent routes forbid connecting.
    pub fn ws_plugin(&self, listen: bool) -> io::Result<Option<&NetworkPlugin>> {
        let mut routes = self.sources().filter_map(|source| {
            let Store::Valid(file) = &source.store else {
                return None;
            };
            if listen {
                file.ws_listen_plugin.as_deref()
            } else {
                file.ws_dial_plugin.as_deref()
            }
        });
        let first = routes.next();
        self.transport("ws", first)?;
        if routes.any(|r| Some(r) != first) {
            return Err(io::Error::other(
                "conflicting WebSocket plugins in machine policy",
            ));
        }
        Ok(first)
    }
}
