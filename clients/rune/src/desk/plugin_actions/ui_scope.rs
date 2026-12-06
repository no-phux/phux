//! Opaque window-owned incarnation fence for confined presentation callbacks.
//! No feature receives a mutable connection or manufactures its namespace.
use crate::desk::Desk;

impl Desk {
    pub(super) fn extension_lifetime_fence(&self) -> crate::features::CallerFence {
        let namespace = self.connection.namespace();
        let route = self.machines.current.clone();
        let origin = self.connection.callback_fence();
        let status = self
            .connection
            .client
            .as_ref()
            .map(|client| client.status());
        Box::new(move |desk| {
            if desk.connection.namespace() != namespace || desk.machines.current != route {
                return false;
            }
            origin.as_ref().map_or_else(
                || desk.connection.client.is_none(),
                |origin| {
                    origin.is_current(&desk.connection)
                        && desk
                            .connection
                            .client
                            .as_ref()
                            .map(|client| client.status())
                            == status
                },
            )
        })
    }

    #[cfg(feature = "plugin-ui")]
    pub(crate) fn extension_presentation_fence(
        &self,
    ) -> Option<crate::features::PresentationFence> {
        let origin = self.connection.callback_fence()?;
        let attached = self
            .connection
            .client
            .as_ref()
            .is_some_and(|c| c.status() == phux_client_runtime::control::Status::Attached);
        if !attached || !origin.is_current(&self.connection) {
            return None;
        }
        Some(Box::new(move |desk| {
            origin.is_current(&desk.connection)
                && desk
                    .connection
                    .client
                    .as_ref()
                    .is_some_and(|c| c.status() == phux_client_runtime::control::Status::Attached)
        }))
    }
}
