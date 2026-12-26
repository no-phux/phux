//! What the running server says of itself.

use std::path::Path;

use phux_config::socket::is_line_two;
use phux_protocol::wire::RemoteListenersReport;

use crate::commands::cli_runtime;
use crate::commands::listening::listening;

#[derive(Debug)]
pub(in crate::commands::doctor) struct ServerInputs {
    pub(in crate::commands::doctor) listeners: Option<RemoteListenersReport>,
    pub(in crate::commands::doctor) push_devices: Option<Vec<String>>,
    pub(in crate::commands::doctor) file_download: bool,
}

/// Ask the server on `socket`. `None` when none answers.
pub(super) fn ask(socket: &Path) -> Option<ServerInputs> {
    if !socket.exists() {
        return None;
    }
    let rt = cli_runtime().ok()?;
    let listeners = rt.block_on(listening(socket)).ok()?.report;
    // Every 2.0 server sends files, and none notifies phones yet.
    if is_line_two(socket) {
        return Some(ServerInputs {
            listeners,
            push_devices: None,
            file_download: true,
        });
    }
    let facts = rt.block_on(phux_client::checklist::host_facts(socket));
    let facts = facts.ok()?;
    Some(ServerInputs {
        listeners,
        push_devices: facts.push_devices,
        file_download: facts.file_download,
    })
}
