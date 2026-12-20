//! The arguments of `phux_rm`, `phux_relaunch` and `phux_organize`. Each
//! struct's JSON Schema is that tool's `inputSchema`, and the tool
//! deserializes its arguments into it.

use schemars::JsonSchema;
use serde::Deserialize;

/// `phux_rm`: remove one stopped pane or empty session.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RmRequest {
    /// Pane selector, session name, or key `^ab23cd`.
    pub target: String,
    /// Required explicit confirmation.
    #[schemars(extend("const" = true))]
    pub confirm: bool,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_relaunch`: start one stopped pane again.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RelaunchRequest {
    /// Pane selector or key `^ab23cd`.
    pub target: String,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_organize`: plan, or apply, the session every pane belongs in.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OrganizeRequest {
    /// Only this session's panes may move.
    pub session: Option<String>,
    /// Carry the plan out. Default false: return the plan only.
    #[serde(default)]
    pub apply: bool,
    /// Repository matching only; send nothing off the machine.
    #[serde(default)]
    pub offline: bool,
    /// Confidence a judgment needs to move a pane (default 0.6).
    #[schemars(range(min = 0, max = 1))]
    pub min_confidence: Option<f64>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}
