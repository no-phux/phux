//! `AGENT_SESSION_ENDPOINT` (behind `features_ext2.AGENT_SESSION_ENDPOINT`):
//! the provider endpoint of one agent session, or the server's typed reason
//! there is none (`docs/protocol-files.md#agent-provider-endpoints`). The
//! answer carries a credential; its `Debug` is redacted, and nothing here
//! logs it. The answer shares the host-service calls' pending map, which a
//! disconnect resolves as [`EndpointError::Disconnected`].

use phux_protocol::agent_endpoint::EndpointAnswer;
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, ErrorCode, FrameKind};
use tokio::sync::oneshot;

use super::{ControlPlane, Pending};

/// Why an `AGENT_SESSION_ENDPOINT` has no answer. A typed "no endpoint" is
/// not an error: it is [`EndpointAnswer::Refused`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EndpointError {
    /// Nothing was sent: the connection is not established.
    #[error("not connected")]
    NotConnected,
    /// Nothing was sent: the server does not advertise
    /// `AGENT_SESSION_ENDPOINT`.
    #[error("this host's phux cannot hand out agent provider endpoints; update it")]
    Unsupported,
    /// The connection ended before the answer.
    #[error("the connection ended before the server answered")]
    Disconnected,
    /// The server refused the request: `PERMISSION_DENIED` for a caller
    /// without input on the parent Terminal and the server, `NOT_FOUND`,
    /// `INVALID_COMMAND` for a resource that is not an agent session, or
    /// `UNREADABLE_REPLY` for an answer this build cannot read.
    #[error("{message}")]
    Refused {
        /// The wire error code.
        code: ErrorCode,
        /// Display-only detail.
        message: String,
    },
}

fn decode(
    answer: Result<CommandResult, oneshot::error::RecvError>,
) -> Result<EndpointAnswer, EndpointError> {
    match answer.map_err(|_| EndpointError::Disconnected)? {
        CommandResult::OkWith(CommandValue::AgentEndpoint(answer)) => Ok(*answer),
        CommandResult::Error { code, message } => Err(EndpointError::Refused { code, message }),
        _ => Err(EndpointError::Refused {
            code: ErrorCode::InternalError,
            message: "AGENT_SESSION_ENDPOINT answered without an endpoint".to_owned(),
        }),
    }
}

impl ControlPlane {
    /// Send one `AGENT_SESSION_ENDPOINT` for `agent_session_id`; the future
    /// resolves with the endpoint or the server's typed refusal.
    pub fn agent_session_endpoint(
        &mut self,
        agent_session_id: ResourceId,
    ) -> Result<
        impl Future<Output = Result<EndpointAnswer, EndpointError>> + Send + use<>,
        EndpointError,
    > {
        if !self.handshake_ready {
            return Err(EndpointError::NotConnected);
        }
        if !self.method_advertised("AGENT_SESSION_ENDPOINT") {
            return Err(EndpointError::Unsupported);
        }
        let request_id = self.next_request_id();
        let (answer_tx, answer) = oneshot::channel();
        self.pending.insert(request_id, Pending::Call);
        self.extensions.calls.insert(request_id, answer_tx);
        self.queue_frame(&FrameKind::Command {
            request_id,
            command: Command::AgentSessionEndpoint { agent_session_id },
        });
        Ok(async move { decode(answer.await) })
    }
}
