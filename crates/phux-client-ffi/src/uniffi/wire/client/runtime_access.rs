//! Snapshot the runtime handle before invoking terminal operations.

use super::*;

impl RemoteClient {
    pub(super) fn runtime_client(&self) -> Option<Client> {
        self.client.lock().unwrap().clone()
    }

    /// Drain under the control lock, then convert to wire records after releasing it.
    pub(super) fn take_records<T, W: From<T>>(
        &self,
        take: impl FnOnce(&mut ControlPlane) -> Vec<T>,
    ) -> Vec<W> {
        self.runtime_client()
            .map_or_default(|client| client.with_control(take).into_iter().map(W::from).collect())
    }

    pub(super) fn with_terminal<T>(
        &self,
        terminal_id: &str,
        call: impl FnOnce(&Client, &ResourceId) -> T,
    ) -> Option<T> {
        let id = id::parse(terminal_id)?;
        let client = self.runtime_client()?;
        Some(call(&client, &id))
    }

    /// [`Self::with_terminal`] for a call the control plane takes directly.
    pub(super) fn with_terminal_control<T>(
        &self,
        terminal_id: &str,
        call: impl FnOnce(&mut ControlPlane, &ResourceId) -> T,
    ) -> Option<T> {
        self.with_terminal(terminal_id, |client, id| {
            client.with_control(|control| call(control, id))
        })
    }
}
