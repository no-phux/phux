//! The documents `phux launch --json` prints and `phux_launch` returns.

use schemars::JsonSchema;
use serde::Serialize;

use crate::agent::document::V1;

/// `phux launch --list --json`: the launchable integrations.
#[derive(Debug, Serialize, JsonSchema)]
pub struct LaunchListDocument {
    /// Document version.
    pub schema_version: V1,
    /// One row per integration.
    pub integrations: Vec<LaunchableDocument>,
}

/// One integration in a [`LaunchListDocument`].
#[derive(Debug, Serialize, JsonSchema)]
pub struct LaunchableDocument {
    /// The `phux launch <id>` name.
    pub integration: String,
    /// The owning plugin.
    pub plugin: String,
    /// Display name, when declared.
    pub display_name: Option<String>,
    /// Package category (`terminal-agent`), when declared.
    pub kind: Option<String>,
    /// The detection slug `phux agent start --kind` resolves against.
    pub agent_kind: Option<String>,
    /// Whether it declares a native transport.
    pub native: bool,
    /// Whether that native transport can start here.
    pub native_available: bool,
    /// Why it cannot, when it cannot.
    pub native_detail: Option<String>,
}

/// `phux launch <integration> --json`: the pane it started.
#[derive(Debug, Serialize, JsonSchema)]
pub struct LaunchedDocument<'a> {
    /// Document version.
    pub schema_version: V1,
    /// The pane's wire-local id.
    pub terminal_id: u32,
    /// The integration launched.
    pub integration: &'a str,
    /// Its plugin.
    pub plugin: &'a str,
    /// The command line the pane runs.
    pub argv: &'a [String],
}
