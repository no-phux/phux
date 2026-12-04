//! Correlated commands whose answer resolves a waiting call (`FORWARD_*`,
//! `MIRROR`, `HOST_CHECKLIST`, `AGENT_SESSION_ENDPOINT`). A disconnect drops every answer slot.

use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, FrameKind};

use super::{ControlPlane, Pending};

impl ControlPlane {
    /// Hand `result` to its call. A caller that stopped waiting for a
    /// forward's open never learns its id, so the runtime closes it for them.
    pub(super) fn resolve_call(&mut self, request_id: u32, result: CommandResult) {
        let Some(answer) = self.extensions.calls.remove(&request_id) else {
            return;
        };
        let Err(CommandResult::OkWith(CommandValue::ForwardOpened(id))) = answer.send(result)
        else {
            return;
        };
        // The close's answer resolves nothing.
        let request_id = self.next_request_id();
        self.pending.insert(request_id, Pending::Call);
        self.queue_frame(&FrameKind::Command {
            request_id,
            command: Command::Forward {
                op: phux_protocol::forward::ForwardOp::Close { id },
            },
        });
    }

    /// Drop every outstanding call's answer slot, resolving it as disconnected.
    pub(super) fn reset_calls(&mut self) {
        self.pending
            .retain(|_, pending| !matches!(pending, Pending::Call));
        self.extensions.calls.clear();
    }
}
