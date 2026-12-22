//! Headless read-modify-write of a session's arrangement record, for the CLI
//! and MCP.
//!
//! [`LayoutOps`] reads the record with `ARRANGEMENT_GET`, translates its keys
//! to live handles ([`crate::layout::wire`]), applies the pure
//! [`apply_mutation`], and writes it back with `ARRANGEMENT_REPLACE` naming
//! the revision it read: a compare-and-swap, retried on `CONFLICT` against a
//! fresh read. Every session has an arrangement, so seeding is the same
//! compare-and-swap: an arrangement with no groups takes the fallback.
//!
//! There is deliberately no headless focus mutation (ADR-0049). Use a
//! dedicated, unsubscribed connection.

use phux_protocol::ids::{ArrangementKey, AuthorityId, GroupId, ResourceId, Revision};
use phux_protocol::wire::frame::{ArrangementValue, ResourceRecord};
use thiserror::Error;

use crate::attach::AttachError;
use crate::layout::wire::{EntryBinding, HandleMap, WireError};
use crate::layout::{ArrangementDoc, LayoutError, MutationError, RebaseConflict};
use crate::org::OrgError;

pub use crate::layout::LayoutMutation;

mod ops;

pub use ops::LayoutOps;

/// Apply one mutation without doing I/O; see [`crate::layout::apply_mutation`].
///
/// # Errors
///
/// Rejects missing/duplicate targets, invalid ratios, same-pane operations,
/// and closing the final pane.
pub fn apply_mutation(
    workspace: &mut ArrangementDoc,
    mutation: &LayoutMutation,
) -> Result<(), LayoutOpsError> {
    crate::layout::apply_mutation(workspace, mutation).map_err(Into::into)
}

impl From<MutationError> for LayoutOpsError {
    fn from(error: MutationError) -> Self {
        match error {
            MutationError::Layout(error) => Self::Layout(error),
            MutationError::ForeignTarget(id) => Self::ForeignTarget(id),
            MutationError::DuplicatePane(id) => Self::DuplicatePane(id),
            MutationError::SamePane => Self::SamePane,
            MutationError::LastPane => Self::LastPane,
            MutationError::NotATab(id) => Self::NotATab(id),
        }
    }
}

/// The one Group that `Scope::Group` metadata lands in.
pub const DEFAULT_LAYOUT_GROUP_ID: GroupId = crate::layout::LAYOUT_METADATA_GROUP;

/// Errors from pure mutations and arrangement requests.
#[derive(Debug, Error)]
pub enum LayoutOpsError {
    /// Transport or framing failed.
    #[error(transparent)]
    Transport(#[from] AttachError),
    /// An existing tree operation rejected the request.
    #[error(transparent)]
    Layout(#[from] LayoutError),
    /// The session has no arrangement, or is not listed.
    #[error("session has no persisted layout")]
    MissingLayout,
    /// A mutation named a pane outside this workspace.
    #[error("pane is not in this session layout: {0:?}")]
    ForeignTarget(ResourceId),
    /// A split tried to insert an id already present in the workspace.
    #[error("pane is already in this session layout: {0:?}")]
    DuplicatePane(ResourceId),
    /// A two-target operation named the same pane twice.
    #[error("layout operation requires two distinct panes")]
    SamePane,
    /// A slot tab edit named a pane that is no tab of any slot.
    #[error("pane is not a tab of a slot: {0:?}")]
    NotATab(ResourceId),
    /// Closing the final pane would produce an unencodable empty workspace.
    #[error("cannot close the final pane in a persisted layout")]
    LastPane,
    /// The server rejected a correlated request.
    #[error("server refused layout request: {0}")]
    Refused(String),
    /// An organization request failed.
    #[error(transparent)]
    Org(#[from] OrgError),
    /// The document names a pane that is not a member record of this server.
    #[error(transparent)]
    Wire(#[from] WireError),
    /// Every compare-and-swap attempt lost to a concurrent writer.
    #[error("the arrangement kept changing underneath this edit; retry")]
    Conflict,
    /// Another client changed the same tab since this edit began. Nothing
    /// was written.
    #[error(transparent)]
    Overlap(#[from] RebaseConflict),
}

/// A session arrangement as read from the server, with what writing it back
/// needs.
#[derive(Debug, Clone)]
pub struct ReadArrangement {
    /// The handle-space document.
    pub document: ArrangementDoc,
    /// The arrangement's key.
    pub key: ArrangementKey,
    /// The revision `document` was read at.
    pub revision: Revision,
    /// Key-to-handle translation for the session's members.
    pub handles: HandleMap,
    /// Entry ids and unplaceable entries, for the write-back.
    pub binding: EntryBinding,
    /// Authority from the same organization inventory as the handle map.
    pub authority: AuthorityId,
    /// Observed members, including execution identities.
    pub members: Vec<ResourceRecord>,
    /// The observed key-space arrangement, including distinct entries of the same resource.
    pub stored: ArrangementValue,
}

#[cfg(test)]
mod tests;
