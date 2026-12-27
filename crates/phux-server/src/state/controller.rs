//! The `phux.controller/v1` record: which connection last typed into a
//! Terminal (`docs/building.md#who-is-typing`).

use super::ClientId;

/// The last key or paste an attached client typed into a Terminal.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Typing {
    at: std::time::Instant,
    by: ClientId,
    /// Text was typed since the last Enter (or `C-c`): a line is pending.
    line_open: bool,
}
