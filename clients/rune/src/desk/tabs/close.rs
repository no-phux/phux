//! Submit confirmed terminal closes through the window's connection.

use phux_client_runtime::control::Status;
use phux_protocol::ids::ResourceId;

use crate::desk::Desk;

impl Desk {
    pub(in crate::desk) fn request_terminal_close(&mut self, ids: Vec<ResourceId>) -> bool {
        if ids.is_empty() {
            return true;
        }
        let request = self.connection.client.as_ref().and_then(|client| {
            client.with_control(|control| {
                if control.connection_epoch() != self.connection.view_epoch
                    || control.status() != Status::Attached
                {
                    return None;
                }
                let (local, satellites): (Vec<_>, Vec<_>) =
                    ids.into_iter().partition(ResourceId::is_local);
                let mut request = if local.is_empty() {
                    None
                } else {
                    Some(control.close_terminals(local)?)
                };
                // The hub has no organization activation for a satellite.
                // Close its pane by the same routed id its stream uses.
                for id in satellites {
                    request = Some(control.kill_terminal(&id));
                }
                request
            })
        });
        self.report_close_submission(request)
    }

    pub(in crate::desk) fn report_close_submission(&mut self, request: Option<u32>) -> bool {
        if request.is_some() {
            return true;
        }
        self.fail(
            "Couldn't close that pane: the connection to phux isn't ready for it. Reconnect, \
             then try again.",
            "Retry",
            Self::reconnect,
        );
        false
    }
}
