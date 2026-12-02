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
}
