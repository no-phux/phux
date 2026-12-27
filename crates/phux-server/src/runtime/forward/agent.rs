//! ssh-agent forwarding on 1.x (`AGENT_OFFER`, `AGENT_REPLY`, behind
//! `features_ext.FORWARD_AGENT`), brokered by [`crate::ssh_agent`]: a client is
//! asked with unjournaled `agent_request` events.

#[cfg(test)]
#[path = "agent_tests.rs"]
mod tests;
