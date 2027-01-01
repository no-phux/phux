//! Wire primitive for `phux upgrade` (ADR-0032): ask the server to
//! graceful-upgrade itself in place.

/// What a server said when asked to graceful-upgrade.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpgradeAck {
    /// The server acked (or blinked) and is re-execing; panes survive.
    Upgrading,
    /// The new program could not take over, and the one before serves again with
    /// everything. What to tell of it.
    WentBack(String),
    /// The server refused, with its reason.
    Refused(String),
    /// The server answered with a frame `upgrade` does not expect.
    Unexpected(String),
}
