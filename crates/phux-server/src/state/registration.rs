use phux_core::ids::ResourceId;

use super::ServerState;
use crate::resource::ResourceKind;

#[cfg(test)]
#[path = "tests/registration.rs"]
mod tests;

/// Why an engine cannot be published under a resource record. Refusal
/// leaves registrations and wire identities unchanged.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ResourceRegistrationError {
    /// There is no resource record to own the engine.
    #[error("resource {0:?} has no record for its engine")]
    NotFound(ResourceId),
    /// The proposed engine contradicts the persistent resource kind.
    #[error("resource {resource:?} is {expected}, but its engine is {actual}")]
    WrongKind {
        /// Resource whose identity must be preserved.
        resource: ResourceId,
        /// Kind recorded in the organization.
        expected: ResourceKind,
        /// Kind served by the proposed engine.
        actual: ResourceKind,
    },
}

impl ServerState {
    /// Everything keyed on a live pane: handles, tokens, subscriptions, and
    /// output pumps. Registering an engine checks its kind and interns its
    /// wire id, so it goes through [`Self::register_resource_handle`].
    #[must_use]
    pub(crate) const fn resources(&self) -> &super::ResourceTable {
        &self.resources
    }

    /// What input to `resource` controls, as its producer declared at spawn
    /// with a [`ControlClass`](phux_protocol::wire::frame::ControlClass)
    /// companion (`docs/resource-kinds.md#authority`); `None` when it
    /// controls nothing.
    #[must_use]
    pub(crate) fn resource_control(
        &self,
        resource: ResourceId,
    ) -> Option<phux_protocol::wire::frame::ControlClass> {
        self.resources
            .handle(resource)?
            .companion::<phux_protocol::wire::frame::ControlClass>()
            .copied()
    }
}
