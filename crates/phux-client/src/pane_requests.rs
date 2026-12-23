//! The arguments of the pane-shaping MCP tools, declared once.
//!
//! `phux_spawn`, `phux_signal`, `phux_tag`, `phux_rename`,
//! `phux_insert_pane`, `phux_move_pane` and `phux_swap_pane` publish each
//! struct's JSON Schema as their `inputSchema` and deserialize the call's
//! arguments into it. Field docs are the property descriptions. The
//! adapter gives a free string or list the bounds every tool takes
//! (1..=4096 bytes, at most 64 items).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::spatial::Direction;

/// `phux_spawn`: an unplaced spawn, or a create beside `target`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SpawnRequest {
    /// Existing local pane beside which to place the new pane.
    pub target: Option<String>,
    /// Route the spawn to a machine linked to this hub (a name from `phux host ls --role
    /// satellite`).
    pub satellite: Option<String>,
    /// Where the new pane goes beside `target`: `horizontal` (default) stacks it below, `vertical`
    /// places it to the right.
    pub split: Option<Direction>,
    /// Fraction of the split `target` keeps, strictly between 0 and 1. Default 0.5.
    #[schemars(extend("exclusiveMinimum" = 0, "exclusiveMaximum" = 1))]
    pub ratio: Option<f64>,
    /// Working directory for the new pane.
    pub cwd: Option<String>,
    /// Command (and arguments) to run instead of the default shell.
    #[serde(default)]
    pub command: Vec<String>,
    /// Keep the pane inspectable this many seconds after its process exits (0: the server's
    /// default). A placed pane also stays in its layout, exited, with its last screen.
    #[schemars(range(min = 0, max = 86400))]
    pub retain_secs: Option<u32>,
    /// Deduplicate an identical spawn. For an unknown placed spawn result, read the receipt with
    /// `phux_terminal_operation` rather than resolving the selector again.
    #[schemars(length(min = 32, max = 32), pattern(r"^[0-9a-fA-F]{32}$"))]
    pub idempotency_key: Option<String>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
    /// Linux: give the pane a private display. GUI apps its command starts open on a headless sway
    /// mirrored from the pane (a surface with control `display`), not on the person's screen; it
    /// starts only when an app connects and ends with the pane.
    pub display: Option<bool>,
}

/// `phux_signal`: one signal to one target's process group.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SignalRequest {
    /// Target selector (resolves to one pane).
    pub target: String,
    /// Which signal to deliver.
    #[schemars(extend("enum" = crate::signal::signal_names()))]
    pub signal: String,
    /// Required true for interrupt, terminate, and kill.
    pub confirm: Option<bool>,
    /// Make the signal safe to retry: a repeat with the same key answers the first signal's result
    /// and delivers nothing. Refused with `unsupported_server` when the server does not advertise
    /// `keyed_signal`.
    #[schemars(length(min = 32, max = 32), pattern(r"^[0-9a-fA-F]{32}$"))]
    pub idempotency_key: Option<String>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// What `phux_tag` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum TagAction {
    /// List each pane's tags.
    Ls,
    /// Add `tags`.
    Add,
    /// Remove `tags`.
    Rm,
}

/// `phux_tag`: list, add, or remove the tags of the panes a selector names.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TagRequest {
    /// `ls` lists each pane's tags; `add` and `rm` edit them.
    pub action: TagAction,
    /// Target selector (session, `session:tab`, `@id`, `.`, `#tag`).
    pub target: String,
    /// Tags to add or remove; required for `add` and `rm`, refused for `ls`.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_rename`: rename a session.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenameRequest {
    /// Current session name.
    pub session: String,
    /// New name.
    pub new_name: String,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_insert_pane`: place an already-created pane beside `target`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InsertPaneRequest {
    /// Existing layout leaf beside which `new_pane` is inserted.
    pub target: String,
    /// Already-created pane to insert; no implicit spawn occurs.
    pub new_pane: String,
    /// The divider: `horizontal` stacks the panes, `vertical` places them side by side, as
    /// `phux_spawn`'s `split`.
    pub direction: Option<Direction>,
    /// Fraction of the split `target` keeps, strictly between 0 and 1. Default 0.5.
    #[schemars(extend("exclusiveMinimum" = 0, "exclusiveMaximum" = 1))]
    pub ratio: Option<f64>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_move_pane`: relocate `source` beside `target`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MovePaneRequest {
    /// Pane to move.
    pub source: String,
    /// Pane to place `source` beside.
    pub target: String,
    /// The divider: `horizontal` stacks the panes, `vertical` places them side by side, as
    /// `phux_spawn`'s `split`.
    pub direction: Option<Direction>,
    /// Fraction of the split `target` keeps, strictly between 0 and 1. Default 0.5.
    #[schemars(extend("exclusiveMinimum" = 0, "exclusiveMaximum" = 1))]
    pub ratio: Option<f64>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_swap_pane`: exchange two leaves in one session's layout.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SwapPaneRequest {
    /// First pane selector.
    pub first: String,
    /// Second pane selector.
    pub second: String,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}
