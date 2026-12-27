//! The variables that say in which pane a program was started.

/// The environment variable the server injects into every pane: that pane's
/// local wire id, written as bare digits (`5`) so shell hooks can prefix `@`
/// themselves.
///
/// Every descendant inherits it, so it is only a claim:
/// `phux_client::own_pane` confirms it.
pub const TERMINAL_ID_ENV: &str = "PHUX_TERMINAL_ID";

/// The socket of the server that gave that id. `PHUX_SOCKET` is a setting, and
/// names another server where somebody set it so.
pub const TERMINAL_SERVER_ENV: &str = "PHUX_TERMINAL_SERVER";
