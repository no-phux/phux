//! What the MCP tools `phux_app_open` and `phux_app_close` take, and what
//! `phux_show` answers.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::agent::document::V1;

/// `phux_app_open`'s arguments.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AppOpenRequest {
    /// A command on Linux, a program on a Mac, or with `browser` the browser (`chrome`, `chromium`,
    /// or a path).
    pub name: String,
    /// Open a web page in the browser `name`, with a fresh profile; implied by `url`.
    pub browser: Option<bool>,
    /// The page the browser opens. Default about:blank.
    pub url: Option<String>,
    /// Keep it off the person's screen. On Linux it always is.
    pub headless: Option<bool>,
    /// Existing pane beside which to place it.
    pub target: Option<String>,
    /// Run it on this satellite (a name from `phux host ls --role satellite`).
    pub satellite: Option<String>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_app_close`'s arguments.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AppCloseRequest {
    /// The app's pane, as `phux_app_open` returned it.
    pub pane: String,
    /// Required explicit destructive-operation confirmation.
    #[schemars(extend("const" = true))]
    pub confirm: bool,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux show`: the tile that shows it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ShowDocument {
    /// Document version.
    pub schema_version: V1,
    /// The tile's number.
    pub terminal_id: u32,
    /// Whether the tile was opened for this, and not one that showed it before.
    pub new: bool,
    /// Whether the content is there after a restart of the server.
    pub kept_over_restart: bool,
}
