//! Dedicated SDK commands and honest, non-PTY receipts.

use phux_protocol::caps::ServerFeatureExt;
use phux_protocol::ids::SessionKey;
use phux_protocol::native_agent::{
    MAX_NATIVE_PENDING, NativeCommand, NativeCommandResult, NativeDisposition, NativeIntent,
    NativeRequest, NativeRequestPayload,
};

use super::{
    Command, CommandResult, CommandValue, ControlPlane, ErrorCode, Event, FrameKind, Pending,
    ResourceId,
};

impl ControlPlane {
    /// Submit an intent to this exact SDK-owned session and activation.
    ///
    /// Invalid intents, unavailable connections, and a full pending queue return
    /// `None` without scheduling anything. The returned operation id identifies
    /// a dedicated [`Event::NativeAgentResult`], not terminal input delivery.
    /// Connection loss resolves it as Unknown; model input is never replayed.
    #[must_use]
    pub fn native_agent_command(
        &mut self,
        agent_session_id: &ResourceId,
        activation: &str,
        intent: NativeIntent,
    ) -> Option<u64> {
        if !self.handshake_ready
            || !self
                .server
                .as_ref()
                .is_some_and(|server| server.has_ext(ServerFeatureExt::NativeAgent))
            || activation.is_empty()
            || intent.validate().is_err()
            || self
                .pending
                .values()
                .filter(|pending| matches!(pending, Pending::NativeAgent { .. }))
                .count()
                >= MAX_NATIVE_PENDING
        {
            return None;
        }
        // Viewers do not share a counter. Random nonzero identities prevent a
        // desktop and a phone from accidentally reserving the same operation.
        let operation_id = self.native_operation_id()?;
        let request = NativeRequest::Command {
            agent_session_id: agent_session_id.clone(),
            command: NativeCommand {
                operation_id,
                activation: activation.to_owned(),
                intent,
            },
        };
        // The transport bounds the entire request, not just the inner intent.
        let request = NativeRequestPayload::new(request).ok()?;
        let request_id = self.next_request_id();
        self.pending.insert(
            request_id,
            Pending::NativeAgent {
                agent_session_id: agent_session_id.clone(),
                operation_id,
            },
        );
        self.queue_frame(&FrameKind::Command {
            request_id,
            command: Command::NativeAgent { request },
        });
        Some(operation_id)
    }

    /// Whether this connection may ask the executing host to list or launch
    /// a native integration: the handshake completed and the server
    /// advertises the capability.
    fn native_launch_ready(&self) -> bool {
        self.handshake_ready
            && self
                .server
                .as_ref()
                .is_some_and(|server| server.has_ext(ServerFeatureExt::NativeAgentLaunch))
    }

    /// Read the executing host's native integration catalog.
    ///
    /// The returned request id correlates a lossless [`Event::CommandResult`]
    /// whose `OkWith(Json)` is a `NativeIntegrationCatalog`; a refusal is the
    /// server's own code. One read is in flight at a time, and connection
    /// loss retires it as Unknown with no replay: a lost reply is never
    /// scheduled again.
    #[must_use]
    pub fn list_native_integrations(&mut self) -> Option<u32> {
        if !self.native_launch_ready()
            || self
                .pending
                .values()
                .any(|pending| matches!(pending, Pending::NativeListIntegrations))
        {
            return None;
        }
        let request = NativeRequestPayload::new(NativeRequest::ListIntegrations {}).ok()?;
        let request_id = self.next_request_id();
        self.pending
            .insert(request_id, Pending::NativeListIntegrations);
        self.queue_frame(&FrameKind::Command {
            request_id,
            command: Command::NativeAgent { request },
        });
        Some(request_id)
    }

    /// Ask the executing host to launch `integration` in `session`'s durable
    /// key at the absolute host directory `cwd`.
    ///
    /// The returned request id correlates a lossless [`Event::CommandResult`]
    /// whose `OkWith(Json)` is the exact `SpawnedNativeAgent` the server
    /// created; that receipt is not readiness on its own. One launch is in
    /// flight at a time, and connection loss retires it as Unknown with no
    /// replay: an uncertain launch could otherwise start a second agent.
    #[must_use]
    pub fn launch_native_integration(
        &mut self,
        integration: &str,
        session: SessionKey,
        cwd: &str,
    ) -> Option<u32> {
        if !self.native_launch_ready()
            || integration.is_empty()
            || !cwd.starts_with('/')
            || self
                .pending
                .values()
                .any(|pending| matches!(pending, Pending::NativeLaunchIntegration))
        {
            return None;
        }
        let request = NativeRequestPayload::new(NativeRequest::LaunchIntegration {
            integration: integration.to_owned(),
            session,
            cwd: cwd.to_owned(),
        })
        .ok()?;
        let request_id = self.next_request_id();
        self.pending
            .insert(request_id, Pending::NativeLaunchIntegration);
        self.queue_frame(&FrameKind::Command {
            request_id,
            command: Command::NativeAgent { request },
        });
        Some(request_id)
    }

    /// Forget the runtime's local correlation for one exact native catalog or
    /// launch request, without sending, cancelling, or replaying anything.
    ///
    /// A window that stops waiting at its own budget uses this so a later
    /// explicit action can ask again; the host operation, if any, is not
    /// cancelled and its late reply becomes an uncorrelated frame. Native
    /// intents and every other pending request are never touched.
    #[must_use]
    pub fn forget_native_request(&mut self, request_id: u32) -> bool {
        match self.pending.get(&request_id) {
            Some(Pending::NativeListIntegrations | Pending::NativeLaunchIntegration) => {
                self.pending.remove(&request_id);
                true
            }
            _ => false,
        }
    }

    fn native_operation_id(&self) -> Option<u64> {
        loop {
            let bytes = *uuid::Uuid::new_v4().as_bytes();
            let id = u64::from_be_bytes(bytes[..8].try_into().ok()?);
            if id != 0
                && !self.pending.values().any(|pending| {
                    matches!(pending,
                Pending::NativeAgent { operation_id, .. } if *operation_id == id)
                })
            {
                return Some(id);
            }
        }
    }

    pub(super) fn fail_native_pending(&mut self, message: &str) {
        // Every native correlation retires as Unknown here: the socket that
        // carried it is gone, so a launch may have run and must never be
        // replayed. Collect first so no slot count can strand a later one.
        let request_ids: Vec<u32> = self
            .pending
            .iter()
            .filter_map(|(&request_id, pending)| {
                matches!(
                    pending,
                    Pending::NativeAgent { .. }
                        | Pending::NativeListIntegrations
                        | Pending::NativeLaunchIntegration
                )
                .then_some(request_id)
            })
            .collect();
        for request_id in request_ids {
            match self.pending.remove(&request_id) {
                Some(Pending::NativeAgent {
                    agent_session_id,
                    operation_id,
                }) => self.resolve_native_agent(
                    agent_session_id,
                    operation_id,
                    CommandResult::Error {
                        code: ErrorCode::InputDeliveryUnknown,
                        message: message.to_owned(),
                    },
                ),
                Some(Pending::NativeListIntegrations | Pending::NativeLaunchIntegration) => self
                    .push_event(Event::CommandResult {
                        request_id,
                        result: CommandResult::Error {
                            code: ErrorCode::InputDeliveryUnknown,
                            message: message.to_owned(),
                        },
                    }),
                _ => {}
            }
        }
    }

    pub(super) fn resolve_native_agent(
        &mut self,
        agent_session_id: ResourceId,
        operation_id: u64,
        result: CommandResult,
    ) {
        let receipt = match result {
            CommandResult::OkWith(CommandValue::Json(json)) => {
                match serde_json::from_str::<NativeCommandResult>(&json) {
                    Ok(receipt) if receipt.operation_id == operation_id => receipt,
                    _ => NativeCommandResult {
                        operation_id,
                        disposition: NativeDisposition::Unknown,
                        detail: Some(
                            "invalid or mismatched native receipt; do not replay the intent".into(),
                        ),
                    },
                }
            }
            CommandResult::Error { code, message } => NativeCommandResult {
                operation_id,
                // `UNSUPPORTED` promises nothing ran, so it is refused like any
                // other definite refusal. A code this build does not know, the
                // client's own `UNREADABLE_REPLY` included, may mean the prompt was
                // delivered: unknown, so the caller does not re-prompt.
                disposition: if matches!(
                    code,
                    ErrorCode::InputDeliveryUnknown
                        | ErrorCode::IncarnationChanged
                        | ErrorCode::InternalError
                        | ErrorCode::Unknown(_)
                ) {
                    NativeDisposition::Unknown
                } else {
                    NativeDisposition::Refused
                },
                detail: Some(message),
            },
            _ => NativeCommandResult {
                operation_id,
                disposition: NativeDisposition::Unknown,
                detail: Some(
                    "server did not return a native receipt; do not replay the intent".into(),
                ),
            },
        };
        self.push_event(Event::NativeAgentResult {
            agent_session_id,
            operation_id,
            disposition: receipt.disposition,
            detail: receipt.detail,
        });
    }
}
