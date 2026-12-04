//! Runtime-owned native-client operations and lossless receipt drains.

use super::{Client, ResourceId};

impl Client {
    /// Upload bytes into the terminal-owning server's sandbox.
    #[must_use]
    pub fn put_file(&self, terminal_id: ResourceId, extension: String, data: Vec<u8>) -> u64 {
        let id = self
            .inner
            .with(|control| control.put_file(terminal_id, extension, data));
        // Immediate validation failures publish a receipt; a harmless extra
        // wake for queued work preserves the edge-triggered contract.
        self.inner.wake();
        id
    }

    /// Publish an immediate binding-boundary upload refusal from the runtime's
    /// correlation sequence.
    #[must_use]
    pub fn refuse_file_upload(&self, message: &str) -> u64 {
        let message = message.to_owned();
        let id = self
            .inner
            .with(|control| control.refuse_file_upload(&message));
        self.inner.wake();
        id
    }

    /// Transcribe a completed upload.
    #[must_use]
    pub fn transcribe(&self, transfer_id: u64) -> u32 {
        let (request_id, refused) = self.inner.with(|control| {
            let request_id = control.transcribe(transfer_id);
            (request_id, request_id == 0)
        });
        if refused {
            self.inner.wake();
        }
        request_id
    }

    /// Send one `MIRROR` to this server, or the satellite `host` names, and
    /// wait for its JSON answer (`docs/resource-kinds.md#standing-mirrors`).
    pub async fn mirror(
        &self,
        host: Option<String>,
        op: phux_protocol::wire::frame::MirrorOp,
    ) -> Result<serde_json::Value, crate::control::MirrorError> {
        let call = self.inner.with(|control| control.mirror(host, op))?;
        call.await
    }

    /// What works on the connected host: the `checklist` document of its
    /// `phux doctor --json` (`docs/troubleshooting.md#what-works-here`).
    pub async fn host_checklist(
        &self,
    ) -> Result<serde_json::Value, crate::control::ChecklistError> {
        let call = self
            .inner
            .with(crate::control::ControlPlane::host_checklist)?;
        call.await
    }

    /// The provider endpoint of agent session `agent_session_id`
    /// (`docs/protocol-files.md#agent-provider-endpoints`): a loopback URL
    /// and its credential on the server's host, or the server's typed
    /// reason there is none. A remote client reaches the port through
    /// [`LocalForwards::ensure`](crate::local_forward::LocalForwards::ensure); the
    /// credential's `Debug` is redacted, so never format it any other way.
    pub async fn agent_session_endpoint(
        &self,
        agent_session_id: phux_protocol::ids::ResourceId,
    ) -> Result<phux_protocol::agent_endpoint::EndpointAnswer, crate::control::EndpointError> {
        let call = self
            .inner
            .with(|control| control.agent_session_endpoint(agent_session_id))?;
        call.await
    }
}
