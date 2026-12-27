//! ssh-agent forwarding on 1.x (`AGENT_OFFER`, `AGENT_REPLY`, behind
//! `features_ext.FORWARD_AGENT`), brokered by [`crate::ssh_agent`]: a client is
//! asked with unjournaled `agent_request` events.

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{AgentEvent, FrameKind, RESOURCE_NOTE_KEY, Scope};
use tokio::sync::mpsc;

use crate::runtime::peer_pane::{PeerPane, pane_of_process};
use crate::ssh_agent::{self, Brokers, Offers};
use crate::state::{ClientId, Outbound, SharedState};

pub(crate) type Broker = ssh_agent::Broker<Offer>;

/// A client serving its agent, and where its events go.
#[derive(Debug)]
pub(crate) struct Offer {
    client: ClientId,
    out_tx: mpsc::Sender<Outbound>,
}

impl Offers for Offer {
    type Client = ClientId;
    type Pane = ResourceId;

    fn client(&self) -> ClientId {
        self.client
    }

    fn is_gone(&self) -> bool {
        self.out_tx.is_closed()
    }

    fn ask(&self, id: u64, pane: Option<ResourceId>, message: Vec<u8>) -> Result<(), &'static str> {
        let event = FrameKind::Event {
            terminal: pane,
            event: AgentEvent::SshAgentRequest { id, message },
            stamp: None,
        };
        let sent = self.out_tx.try_send(Outbound::Frame(event));
        sent.map_err(|_| "the offering client is not keeping up")
    }
}

impl Brokers for SharedState {
    type Offer = Offer;

    fn broker<R>(&self, step: impl FnOnce(&mut Broker) -> R) -> R {
        self.with_mut(|s| step(s.forward_agent_mut()))
    }

    fn pane_of(&self, pid: i32) -> Option<ResourceId> {
        match self.with(|s| pane_of_process(s, pid)) {
            PeerPane::In(pane) => Some(pane),
            PeerPane::Outside | PeerPane::Unknown => None,
        }
    }

    fn note(&self, pane: &ResourceId, title: &str, body: String) {
        let at = phux_resource::now_unix_ms();
        let note = serde_json::json!({"level": "info", "title": title, "body": body, "at": at});
        self.with_mut(|s| {
            // A connection can outlive its pane.
            if s.idspace.resource_from_wire(pane).is_some() && s.forward_agent_mut().note_due(pane)
            {
                let scope = Scope::Resource(pane.clone());
                s.metadata_set(&scope, RESOURCE_NOTE_KEY, note.to_string().into_bytes());
            }
        });
    }

    fn who(&self, client: ClientId) -> (crate::audit::AuditActor, u64, Option<String>) {
        (self.with(|s| s.audit_actor(client)), client.0, None)
    }
}

#[cfg(test)]
#[path = "agent_tests.rs"]
mod tests;
