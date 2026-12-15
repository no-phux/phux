//! Correlated commands whose answer resolves a waiting call (`FORWARD_*`,
//! `MIRROR`, `HOST_CHECKLIST`, `AGENT_SESSION_ENDPOINT`). A disconnect drops every answer slot.

use phux_protocol::wire::frame::{Command, CommandResult, CommandValue};
use tokio::sync::oneshot;

use super::{ControlPlane, Pending};

impl ControlPlane {
    pub(super) fn queue_call(&mut self, command: Command) -> oneshot::Receiver<CommandResult> {
        let (sender, answer) = oneshot::channel();
        self.queue_command(command, Pending::Call(Some(sender)));
        answer
    }

    /// Hand `result` to its call. A caller that stopped waiting for a
    /// forward's open never learns its id, so the runtime closes it for them.
    pub(super) fn resolve_call(
        &mut self,
        answer: oneshot::Sender<CommandResult>,
        result: CommandResult,
    ) {
        let Err(CommandResult::OkWith(CommandValue::ForwardOpened(id))) = answer.send(result)
        else {
            return;
        };
        // The close's answer resolves nothing.
        self.queue_command(
            Command::Forward {
                op: phux_protocol::forward::ForwardOp::Close { id },
            },
            Pending::Call(None),
        );
    }
}
