//! Who a connection is to the server it reaches (ADR-0106): one
//! `GET_METADATA` of the read-only `phux.whoami/v1` Global key, which the
//! server answers from the connection's own identity.
//!
//! Shared by `phux whoami` and the `phux_whoami` MCP tool. Each surface
//! dials, then prints the record or the refusal on its own channel.

use schemars::JsonSchema;
use serde::Deserialize;

/// `phux_whoami`: who this connection is to one server.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WhoamiRequest {
    /// Override the UDS path of the server to diagnose. Defaults to `PHUX_SOCKET` or the daemon
    /// default.
    pub socket: Option<String>,
}

#[cfg(test)]
mod tests {}
