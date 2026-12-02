//! Runtime-owned native-client operations and lossless receipt drains.

use super::{Client, ResourceId};
use crate::control::{
    CheckoutResponse, ControlPlane, FileUploadReceipt, GlobalMetadata, PathAnswer,
};
use phux_protocol::checkout::CheckoutRequest;
use phux_protocol::ids::SatelliteHost;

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

    /// Drain file-upload receipts.
    #[must_use]
    pub fn take_file_upload_receipts(&self) -> Vec<FileUploadReceipt> {
        self.inner.with(ControlPlane::take_file_upload_receipts)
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

    /// Query paths on the serving host or an explicitly named satellite.
    /// Returns zero if the server lacks the extended capability or the
    /// bounded queue is full; no request is sent in either case.
    #[must_use]
    pub fn path_query(
        &self,
        root: String,
        query: String,
        recursive: bool,
        host: Option<SatelliteHost>,
    ) -> u32 {
        self.inner
            .with(|control| control.path_query(root, query, recursive, host))
    }

    /// Drain correlated, typed path results, including disconnect cancellations.
    #[must_use]
    pub fn take_path_answers(&self) -> Vec<PathAnswer> {
        self.inner.with(ControlPlane::take_path_answers)
    }

    /// Run one checkout method on the checkout `terminal_id` is in. Returns
    /// zero, sending nothing, when the server lacks `CHECKOUT`, the request
    /// is malformed or too large, or the bounded answer queue is full.
    #[must_use]
    pub fn checkout(&self, terminal_id: ResourceId, request: CheckoutRequest) -> u32 {
        self.inner
            .with(|control| control.checkout(terminal_id, request))
    }

    /// Drain correlated checkout answers, including disconnect cancellations.
    #[must_use]
    pub fn take_checkout_answers(&self) -> Vec<CheckoutResponse> {
        self.inner.with(ControlPlane::take_checkout_answers)
    }

    /// Subscribe to and read one `Global` metadata key; see
    /// [`ControlPlane::watch_global_metadata`]. Zero means nothing was sent.
    #[must_use]
    pub fn watch_global_metadata(&self, key: String) -> u32 {
        self.inner
            .with(|control| control.watch_global_metadata(key))
    }

    /// Drain watched `Global` metadata values, newest per key.
    #[must_use]
    pub fn take_global_metadata(&self) -> Vec<GlobalMetadata> {
        self.inner.with(ControlPlane::take_global_metadata)
    }
}

impl Client {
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
