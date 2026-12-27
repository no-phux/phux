//! Graceful-upgrade orchestration (ADR-0032): build the handoff blob, clear
//! `FD_CLOEXEC` on inherited descriptors, validate the binary, and re-exec it
//! as `server --resume <fd>` with the effective runtime flags.
//! [`prepare_upgrade`] is reversible; [`UpgradePlan::exec`] is not, and the
//! caller acks the client between the two.

pub(crate) mod gate;
pub(crate) mod kinds;
mod plan;
pub(crate) use plan::FdFlagsGuard;

#[cfg(test)]
mod tests;
pub(super) mod validate;

pub(crate) use validate::have_same_bytes;
pub(crate) use validate::{
    InheritedUpgradeEnv, PROBE_TIMEOUT, PinnedExecutable, cleanup_executable_snapshot,
    pin_validated_executable, preflight_blob,
};

const UPGRADE_SOURCE_EXE: &str = crate::upgrade::SOURCE_EXE_ENV;
const UPGRADE_SNAPSHOT_DIR: &str = crate::upgrade::SNAPSHOT_DIR_ENV;

/// Errors preparing a graceful upgrade. Any of these leaves the running server
/// untouched (the children are never stranded — see the module docs).
#[derive(Debug, thiserror::Error)]
pub(crate) enum UpgradeError {
    /// The server hasn't captured its upgrade context yet (not serving).
    #[error("server not ready for upgrade (no listener context)")]
    NoContext,
    /// The handoff blob could not be serialized.
    #[error("serialize handoff blob: {0}")]
    Blob(#[from] crate::upgrade::blob::BlobError),
    /// A descriptor / temp-file operation failed.
    #[error("upgrade io: {0}")]
    Io(#[from] std::io::Error),
    /// The on-disk binary failed its pre-commit validation, so the upgrade is
    /// aborted before anything irreversible happens.
    #[error("new binary failed validation: {0}")]
    Validation(String),
    /// Process supervision has no handoff across exec.
    #[error("cannot upgrade while a process resource is active; wait for it to exit or stop it")]
    ActiveProcess,
    /// The resumed image would start with `--hub` and fail to validate the
    /// on-disk satellite registry after the irreversible exec, so the
    /// upgrade is refused while the panes are still ours.
    #[error("satellite registry would fail hub startup after upgrade: {0}")]
    HubRegistry(String),
    /// The live session tree changed while the upgrade was being prepared.
    #[error("server state changed while preparing the upgrade; retry the upgrade")]
    TreeChanged,
    /// A pane's engine is gone or stopped while it handed over, as its program
    /// ended. Same class as [`Self::TreeChanged`]: the reap is imminent.
    #[error("pane {pane:?} is exiting and not yet reaped; retry the upgrade")]
    PaneExiting {
        /// The pane whose engine is gone.
        pane: phux_core::ids::ResourceId,
    },
    /// A pane must carry both sides of a PTY handoff or neither side. A
    /// missing master with a live child means its `dup` failed, which is
    /// the server out of file descriptors.
    #[error(
        "pane {pane:?} could not hand off its PTY (master fd and child pid must both be \
         present; a failed dup usually means the server is out of file descriptors, see the \
         server log)"
    )]
    InvalidPaneHandoff {
        /// The pane whose actor returned an inconsistent pair.
        pane: phux_core::ids::ResourceId,
    },
    /// A pane did not hand over within the window that all share. It hands over
    /// once its program has taken everything that was typed.
    #[error(
        "a pane did not hand over in time, as its program does not read what was typed; \
         retry the upgrade when it does"
    )]
    HandoffDeadline {
        /// The pane that was waited for.
        pane: phux_core::ids::ResourceId,
    },
    /// SDK-owned streams are part of a durable provider session, so unlike
    /// optional attached streams they may never be dropped at an upgrade cut.
    #[error("native agent {agent:?} did not provide its mandatory upgrade cut")]
    NativeAgentHandoff {
        agent: phux_protocol::ids::ResourceId,
    },
}
