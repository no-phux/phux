//! No ssh-agent forwarding off Unix: nothing is offered or asked.

use std::sync::Arc;

use phux_client_runtime::Client;
use phux_client_runtime::control::forward::AgentRequest;

use super::Desk;

#[derive(Debug, Default)]
pub(super) struct AgentForward;

impl Desk {
    pub(super) const fn pump_agent(&mut self, _: &Arc<Client>) -> bool {
        false
    }

    pub(super) fn agent_request(&self, _: AgentRequest) -> bool {
        false
    }

    pub(super) const fn agent_sign_key(
        &mut self,
        _: &rune::KeyEvent,
        _: &rune::Tx,
    ) -> Option<bool> {
        None
    }

    pub(super) const fn answer_agent_question(&mut self, _: bool) -> bool {
        false
    }
}
