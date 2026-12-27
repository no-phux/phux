//! What the running server says of itself.

use std::path::Path;

use phux_protocol::wire::RemoteListenersReport;

use crate::commands::cli_runtime;
use crate::commands::listening::listening;

#[derive(Debug)]
pub(in crate::commands::doctor) struct ServerInputs {
    pub(in crate::commands::doctor) listeners: Option<RemoteListenersReport>,
}

/// Ask the server on `socket`. `None` when none answers.
pub(super) fn ask(socket: &Path) -> Option<ServerInputs> {
    if !socket.exists() {
        return None;
    }
    let rt = cli_runtime().ok()?;
    let listeners = rt.block_on(listening(socket)).ok()?.report;
    Some(ServerInputs { listeners })
}
