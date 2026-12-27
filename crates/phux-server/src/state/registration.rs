use phux_core::ids::ResourceId;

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
