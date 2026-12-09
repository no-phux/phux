//! Undo Close: close terminals with a grace the server keeps, and put them
//! back (`HOLD_CLOSE`, `REOPEN_CLOSED`).

use std::time::Duration;

use phux_protocol::caps::ServerFeatureExt2;
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::Command;

use crate::control::ControlPlane;

impl ControlPlane {
    /// Whether the server keeps closed terminals for Undo Close.
    #[must_use]
    pub fn undo_close_supported(&self) -> bool {
        self.handshake_ready
            && (self.server.as_ref())
                .is_some_and(|server| server.features_ext2.contains(ServerFeatureExt2::UndoClose))
    }

    /// Take `ids` (one session's terminals) out of their layout now, keep
    /// them running for `grace`, then close them; with `end_session` their
    /// session closes too. `None` when the server can't hold them; the reply
    /// is [`crate::control::Event::CommandResult`].
    pub fn hold_close(
        &mut self,
        ids: Vec<ResourceId>,
        grace: Duration,
        end_session: bool,
    ) -> Option<u32> {
        if !self.undo_close_supported() || ids.is_empty() {
            return None;
        }
        let grace_ms = u32::try_from(grace.as_millis()).unwrap_or(u32::MAX);
        Some(self.send_command(Command::HoldClose {
            ids,
            grace_ms,
            end_session,
        }))
    }

    /// Put back the held closes naming `ids`, or the newest with none. The
    /// reply ([`crate::control::Event::CommandResult`]) names a terminal to
    /// show, or is an error when nothing is left to reopen.
    pub fn reopen_closed(&mut self, ids: Vec<ResourceId>) -> Option<u32> {
        self.undo_close_supported()
            .then(|| self.send_command(Command::ReopenClosed { ids }))
    }
}
