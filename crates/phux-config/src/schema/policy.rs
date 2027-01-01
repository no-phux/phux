//! `[policy]`: who may connect.

use serde::{Deserialize, Serialize};

/// `[policy]`: the server's authorization posture
/// (`docs/remote.md#who-can-connect`). Read once at start.
#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema,
)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct PolicyCfg {
    /// Unset is `local`, and a configured remote entry point or workload
    /// authority location then refuses to start.
    pub mode: Option<PolicyMode>,
    /// Under `paired`, admit this machine's owner's own tailnet devices over
    /// the tailnet QUIC listener with no token or certificate, on the local
    /// Tailscale client's word (`docs/config.md#tailnet-owner-devices`).
    pub tailnet_owner: bool,
}

/// The two closed policy modes (`docs/remote.md#who-can-connect`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum PolicyMode {
    /// Owner's Unix socket only; a configured remote listener refuses start.
    Local,
    /// Every TLS connection must present an enrolled workload certificate.
    Paired,
}
