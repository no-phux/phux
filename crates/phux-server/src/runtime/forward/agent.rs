//! ssh-agent forwarding on 1.x (`AGENT_OFFER`, `AGENT_REPLY`, behind
//! `features_ext.FORWARD_AGENT`), brokered by [`crate::ssh_agent`]: a client is
//! asked with unjournaled `agent_request` events.

use std::path::Path;

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{
    AgentEvent, CommandResult, ErrorCode, FrameKind, RESOURCE_NOTE_KEY, Scope,
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::runtime::commands::CommandContext;
use crate::runtime::peer_pane::{PeerPane, pane_of_process};
use crate::ssh_agent::{self, Asked, Brokers, Offers};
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

    fn record(&self, asked: Asked<ClientId>) {
        let kind = crate::audit::Kind::ForwardAgentSign;
        audit(
            self,
            kind,
            asked.client,
            "AGENT_SIGN",
            Some(asked.key),
            asked.result,
            asked.request,
        );
    }
}

/// `client`'s connection ended.
pub(super) fn withdraw(state: &SharedState, client: ClientId) {
    state.with_mut(|s| s.forward_agent_mut().withdraw(client));
}

/// `AGENT_OFFER` and `AGENT_REPLY`, answered on the dispatcher.
pub(super) fn admit(ctx: &CommandContext, op: phux_protocol::forward::ForwardOp) -> CommandResult {
    use phux_protocol::forward::ForwardOp;
    if ctx.state.with(|s| s.forward_agent().socket.is_none()) {
        return CommandResult::error(
            ErrorCode::Unsupported,
            "ssh-agent forwarding is turned off on this server (`[forward] agent = false`)",
        );
    }
    match op {
        ForwardOp::AgentOffer => {
            ctx.state.with_mut(|s| {
                s.forward_agent_mut().offer(Offer {
                    client: ctx.client_id,
                    out_tx: ctx.out_tx.clone(),
                });
            });
            audit(
                &ctx.state,
                crate::audit::Kind::ForwardAgentOffer,
                Some(ctx.client_id),
                "AGENT_OFFER",
                None,
                Ok(()),
                None,
            );
            CommandResult::Ok
        }
        ForwardOp::AgentReply { id, message } => {
            if ctx
                .state
                .with_mut(|s| s.forward_agent_mut().reply(ctx.client_id, id, message))
            {
                CommandResult::Ok
            } else {
                CommandResult::error(
                    ErrorCode::NotFound,
                    format!("no ssh-agent request {id} is waiting on this connection"),
                )
            }
        }
        _ => CommandResult::error(ErrorCode::InternalError, "not an ssh-agent command"),
    }
}

/// Serve the broker socket when `[forward] agent` is on. Without it there is no
/// bit and no `SSH_AUTH_SOCK`.
pub(in crate::runtime) fn start(state: &SharedState, root: &CancellationToken) {
    let server_socket = state.with(|s| {
        let socket = s.config().server_socket_path().map(Path::to_path_buf);
        socket.filter(|_| s.config().forward.agent)
    });
    if let Some(server_socket) = server_socket {
        ssh_agent::start(state, &server_socket, root);
    }
}

/// One audit record: `client` is the offering client (the server itself
/// when there is none), `target` the key's fingerprint.
fn audit(
    state: &SharedState,
    kind: crate::audit::Kind,
    client: Option<ClientId>,
    action: &str,
    target: Option<String>,
    result: Result<(), &'static str>,
    request: Option<u64>,
) {
    if !crate::audit::enabled() {
        return;
    }
    let actor = client.map_or_else(crate::audit::AuditActor::server, |client| {
        state.with(|s| s.audit_actor(client))
    });
    let outcome = match result {
        Ok(()) => crate::audit::Outcome::Allowed,
        Err(_) => crate::audit::Outcome::Denied,
    };
    crate::audit::emit(
        kind,
        actor,
        action,
        target,
        outcome,
        serde_json::json!({
            "client": client.map(|client| client.0),
            "request": request,
            "reason": result.err(),
        }),
    );
}

#[cfg(test)]
#[path = "agent_tests.rs"]
mod tests;
