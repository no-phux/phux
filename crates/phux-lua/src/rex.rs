//! What Rex's methods take and answer, whichever server they run on.

use std::path::PathBuf;

use serde_json::{Value, json};

pub(crate) mod args;
pub(crate) mod dirs;
pub(crate) mod events;
pub(crate) mod ids;
pub(crate) mod launch;
pub(crate) mod terminal;

/// Methods that act on a client's view (focus, zoom, layers, undo), which
/// only a host with a client can perform.
pub const CLIENT_METHODS: &[&str] = &[
    "session.focus_block",
    "session.focus_direction",
    "session.focus_next_pane",
    "session.focus_previous_pane",
    "session.focus_window",
    "session.focus_next_window",
    "session.focus_previous_window",
    "session.zoom_block",
    "session.new_layer",
    "session.float_block",
    "session.close_layer",
    "session.resize_layer",
    "session.raise_layer",
    "session.lower_layer",
    "session.set_layer_state",
    "client.undo_close",
];

/// The socket of the phux server this user runs: `$PHUX_SOCKET`, else the
/// profile's default.
#[must_use]
#[allow(
    clippy::unnecessary_wraps,
    reason = "a host without a default server answers None"
)]
pub fn default_socket() -> Option<PathBuf> {
    Some(phux_config::socket::default_socket_path())
}

/// `server.version`: this phux build, which speaks the server's protocol.
pub(crate) fn version() -> Value {
    json!({
        "rex_version": env!("CARGO_PKG_VERSION"),
        "platform": platform(),
        "dirty": false,
    })
}

/// The build's platform in Rex's spelling, such as `darwin_arm64`.
fn platform() -> String {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        other => other,
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "amd64",
        other => other,
    };
    format!("{os}_{arch}")
}
