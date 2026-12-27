//! The graceful-upgrade state blob's tree (ADR-0032):
//! [`ServerState::assemble_upgrade_blob`] walks the live sessions, windows and
//! panes into a [`StateBlob`](crate::upgrade::blob::StateBlob), and
//! [`ServerState::rebuild_from_blob`] reconstructs that tree in the re-exec'd
//! image. What a kind's engines carry is its app's: each app writes its own
//! part of the blob at the cut and rebuilds it through a [`KindRebuild`]
//! (`runtime::apps`), so this module names no engine.
//!
//! The blob carries the organization records ([`OrgBlob`]) and, for each
//! carried session and resource, its wire id and record key, so the resumed
//! image rebinds the same records to new handles under the same wire ids.
//! Windows are synthesized (one per session with live panes): the window
//! wire ids `GET_STATE` reports must survive the upgrade.

/// Errors rebuilding a [`ServerState`] from a [`StateBlob`].
#[derive(Debug, thiserror::Error)]
pub(crate) enum RebuildError {
    /// A rebuilt engine does not match the resource record it would own.
    #[error("engine registration: {0}")]
    Registration(#[from] super::ResourceRegistrationError),
    /// The carried records break an organization invariant.
    #[error("organization rebuild: {0}")]
    Organization(#[from] phux_core::InvariantViolation),
    /// The store refused the carried records.
    #[error("organization store: {0}")]
    Store(#[from] crate::org_store::StoreError),
    /// An engine could not be rebuilt around what its app carried.
    #[error("actor rebuild: {0}")]
    Actor(#[source] Box<dyn std::error::Error + Send + Sync>),
    /// The blob references a wire id that no earlier entity defined (e.g. a
    /// window naming a session not in the blob), or a key no record has.
    #[error("blob references unknown {kind} wire id {id}")]
    DanglingRef {
        /// Which kind of entity the dangling id was expected to name.
        kind: &'static str,
        /// The unresolved wire id.
        id: u32,
    },
    /// A PTY-backed pane must carry both inherited identities.
    #[error("pane wire id {wire_id} has only one of master fd and child pid")]
    InvalidPtyPair {
        /// Stable pane identity from the handoff blob.
        wire_id: u32,
    },
    /// The blob lists the same wire id twice for one kind of entity.
    #[error("blob repeats {kind} wire id {id}")]
    DuplicateId {
        /// Which kind of entity repeated.
        kind: &'static str,
        /// The repeated wire id.
        id: u32,
    },
}

#[cfg(test)]
pub(crate) mod tests;

mod assemble;
mod import;
mod rebuild;
mod resume;
mod validate;

#[allow(unused_imports, reason = "re-export for siblings")]
use assemble::*;
