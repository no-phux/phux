//! `[forward]`: what `phux forward` may reach from this server, and
//! whether it brokers ssh-agent requests.

use serde::{Deserialize, Serialize};

/// `[forward]` table: TCP port and ssh-agent forwarding
/// (`docs/ssh.md#forwarding-a-port`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct ForwardCfg {
    /// Serve `phux forward`. Off, the server does not advertise
    /// `FORWARD_TCP` and refuses the commands.
    pub tcp: bool,
    /// Targets a client may reach besides this machine's loopback, each a
    /// `host:port` or `ip:port` (`[::1]:port` for IPv6), or an absolute
    /// Unix socket path, matched exactly. No Unix socket is reachable
    /// unless listed here. The server dials these, so list only what every
    /// holder of input rights on it may reach. The path is dialed as
    /// written, links followed: list only a socket whose directories no
    /// untrusted user can write, or one could swap in a link to any socket
    /// the server's user can open.
    pub allow: Vec<String>,
    /// Broker ssh-agent requests from this server's panes to a client that
    /// serves its agent (`forward-agent` on its `[[remote]]` entry, or
    /// `phux forward --agent`). On, every pane started afterwards gets
    /// `SSH_AUTH_SOCK` pointing at the server's broker socket, replacing
    /// any agent the server's own environment named. Off, the server does
    /// not advertise `FORWARD_AGENT`, refuses the commands, and leaves
    /// `SSH_AUTH_SOCK` alone.
    pub agent: bool,
}

impl Default for ForwardCfg {
    fn default() -> Self {
        Self {
            tcp: true,
            allow: Vec::new(),
            agent: false,
        }
    }
}
