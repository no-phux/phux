//! Graceful-upgrade orchestration (ADR-0032): build the handoff blob, clear
//! `FD_CLOEXEC` on inherited descriptors, validate the binary, and re-exec it
//! as `server --resume <fd>` with the effective runtime flags.
//! [`prepare_upgrade`] is reversible; [`UpgradePlan::exec`] is not, and the
//! caller acks the client between the two.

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
    /// A descriptor / temp-file operation failed.
    #[error("upgrade io: {0}")]
    Io(#[from] std::io::Error),
    /// The on-disk binary failed its pre-commit validation, so the upgrade is
    /// aborted before anything irreversible happens.
    #[error("new binary failed validation: {0}")]
    Validation(String),
}
