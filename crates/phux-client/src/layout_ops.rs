//! Reading a session's arrangement record in handle space.

use thiserror::Error;

use crate::attach::AttachError;
use crate::org::OrgError;

mod ops;

pub(crate) use ops::LayoutOps;

/// Why an arrangement was not read.
#[derive(Debug, Error)]
pub(crate) enum LayoutOpsError {
    /// Transport or framing failed.
    #[error(transparent)]
    Transport(#[from] AttachError),
    /// The session has no arrangement, or is not listed.
    #[error("session has no persisted layout")]
    MissingLayout,
    /// An organization request failed.
    #[error(transparent)]
    Org(#[from] OrgError),
}

#[cfg(test)]
mod tests;
