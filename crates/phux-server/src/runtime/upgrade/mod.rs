//! Graceful-upgrade orchestration (ADR-0032): build the handoff blob, clear
//! `FD_CLOEXEC` on inherited descriptors, validate the binary, and re-exec it
//! as `server --resume <fd>` with the effective runtime flags.
//! [`prepare_upgrade`] is reversible; [`UpgradePlan::exec`] is not, and the
//! caller acks the client between the two.

use std::os::fd::{AsRawFd, BorrowedFd, OwnedFd, RawFd};
use std::path::PathBuf;
use std::time::Duration;

use futures_util::future::join_all;

use super::RuntimeFlags;
pub(crate) mod gate;
pub(crate) mod kinds;
mod plan;
use crate::runtime::upgrade::kinds::UpgradeCut;
use crate::state::SharedState;
use crate::upgrade::blob::StateBlob;
pub(crate) use plan::FdFlagsGuard;
use plan::Staged;
pub(in crate::runtime) use plan::UpgradePlan;

#[cfg(test)]
mod tests;
pub(super) mod validate;

#[cfg(feature = "line2")]
pub(crate) use validate::have_same_bytes;
pub(crate) use validate::{
    InheritedUpgradeEnv, PROBE_TIMEOUT, PinnedExecutable, cleanup_executable_snapshot,
    pin_validated_executable, preflight_blob,
};

const PANE_HANDOFF_TIMEOUT: Duration = Duration::from_secs(2);
/// How often to capture again when the tree moved during the capture.
const CAPTURE_ATTEMPTS: u32 = 5;
/// What a capture first leaves to exits, closes and clients that waited for
/// this thread, growing with each attempt.
const SETTLE: Duration = Duration::from_millis(20);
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

impl UpgradeError {
    /// The one pane that is in the way.
    pub(super) const fn pane(&self) -> Option<phux_core::ids::ResourceId> {
        match self {
            Self::PaneExiting { pane }
            | Self::InvalidPaneHandoff { pane }
            | Self::HandoffDeadline { pane } => Some(*pane),
            _ => None,
        }
    }
}

/// Everything `prepare_upgrade` reads out of the live server under one lock,
/// before it starts awaiting pane actors.
struct UpgradeContext {
    listener_fd: RawFd,
    socket_path: PathBuf,
    flags: RuntimeFlags,
    /// The serializable tree as it stood when the actor set was chosen. The
    /// blob is reassembled only if the tree still matches this exactly.
    tree_identity: StateBlob,
}

/// Do everything reversible: snapshot the tree into a handoff blob, stage it in
/// an inheritable temp file, clear `FD_CLOEXEC` on the blob / listener / every
/// pane master, and validate the on-disk binary. Returns a [`UpgradePlan`] the
/// caller execs *after* acking the client.
pub(super) async fn prepare_upgrade(state: &SharedState) -> Result<UpgradePlan, UpgradeError> {
    // Sidecars stop before anything irreversible. A failure below starts
    // them again; a successful exec replaces the process, and the resumed
    // image starts them after accept. They are not in the state blob.
    state.pause_sidecars().await;
    match prepare_upgrade_inner(state).await {
        Ok(plan) => Ok(plan),
        Err(err) => {
            state.resume_sidecars();
            Err(err)
        }
    }
}

async fn prepare_upgrade_inner(state: &SharedState) -> Result<UpgradePlan, UpgradeError> {
    validate_upgrade_org(state)?;
    let flags = upgrade_flags(state)?;
    refuse_invalid_hub_registry(state, &flags)?;
    // The slow checks of the new binary block this thread, so they come
    // before anything is captured.
    let executable = pin_validated_executable(flags.upgrade_source_exe.as_deref())?;
    let mut attempt = 1;
    loop {
        tokio::time::sleep(SETTLE * attempt).await;
        match capture(state, &executable).await {
            // A pane exited or a request landed during the capture. That
            // must not refuse a server whose panes come and go.
            Err(UpgradeError::TreeChanged | UpgradeError::PaneExiting { .. })
                if attempt < CAPTURE_ATTEMPTS =>
            {
                attempt += 1;
            }
            Err(error) => return Err(error),
            Ok(captured) => return Ok(captured.into_plan(executable)),
        }
    }
}

/// A staged handoff the new binary has read and accepted.
struct Captured {
    context: UpgradeContext,
    listener: OwnedFd,
    staged: Staged,
    cuts: Vec<Box<dyn UpgradeCut>>,
    held: gate::Closed,
}

impl Captured {
    fn into_plan(self, executable: PinnedExecutable) -> UpgradePlan {
        UpgradePlan {
            executable,
            socket_path: self.context.socket_path,
            flags: self.context.flags,
            listener_fd: self.context.listener_fd,
            listener: self.listener,
            staged: self.staged,
            cuts: self.cuts,
            held: self.held,
        }
    }
}

/// Cut every kind from one tree, stage it, and have the candidate read it.
/// Client frames are held from here on.
async fn capture(
    state: &SharedState,
    executable: &PinnedExecutable,
) -> Result<Captured, UpgradeError> {
    let gate = state.with(|s| s.upgrade_gate().clone());
    let held = gate.close().ok_or(UpgradeError::TreeChanged)?;
    validate_upgrade_org(state)?;
    let mut cuts = crate::runtime::upgrade::kinds::begin(state).ok_or(UpgradeError::TreeChanged)?;
    let context = capture_upgrade_context(state)?;
    let staged: Result<_, UpgradeError> = async {
        // No await since the capture: each kind chooses what it carries
        // from the same tree.
        let cutting: Vec<_> = cuts
            .iter_mut()
            .map(|cut| cut.cut(state, PANE_HANDOFF_TIMEOUT))
            .collect();
        let listener = dup_listener(context.listener_fd)?;
        join_all(cutting)
            .await
            .into_iter()
            .collect::<Result<(), _>>()?;
        let blob = reassemble_unchanged_tree(
            state,
            context.listener_fd,
            listener.as_raw_fd(),
            &context.tree_identity,
            &cuts,
        )?;
        let mut staged = Staged::write(state, context.listener_fd, blob, &cuts)?;
        preflight_blob(&executable.path, &mut staged.file, PROBE_TIMEOUT)?;
        // Handoffs yield. A different connection may have written since the
        // initial validation.
        validate_upgrade_org(state)?;
        Ok((listener, staged))
    }
    .await;
    match staged {
        Ok((listener, staged)) => Ok(Captured {
            context,
            listener,
            staged,
            cuts,
            held,
        }),
        Err(error) => {
            // Await responsive actors before reporting the failure (#1035).
            // Drop retains responsibility for actors that miss rollback's
            // deadline, including ones that never answered their initial cut.
            lift(&mut cuts).await;
            Err(error)
        }
    }
}

fn validate_upgrade_org(state: &SharedState) -> Result<(), UpgradeError> {
    state.with_mut(|s| {
        // Processes have no pane handle or blob entry. Check the live authority
        // again after handoffs and immediately before exec, including Starting
        // and Stopping activations whose children may still need reaping.
        if s.resources().has_supervised_executions()
            || s.org().resources().any(|resource| {
                resource.kind == phux_core::ResourceKind::Process
                    && resource
                        .activation
                        .as_ref()
                        .is_some_and(|a| a.state.is_current())
            })
        {
            return Err(UpgradeError::ActiveProcess);
        }
        s.validate_org_store()
            .map_err(|error| UpgradeError::Validation(error.to_string()))
    })
}

/// Lift every kind's cut concurrently, each within its own bound.
async fn lift(cuts: &mut [Box<dyn UpgradeCut>]) {
    join_all(cuts.iter_mut().map(|cut| cut.lift())).await;
}

/// The flags the resumed image must serve.
fn upgrade_flags(state: &SharedState) -> Result<RuntimeFlags, UpgradeError> {
    state
        .with(|s| {
            let (_, _, flags) = s.lifecycle().upgrade_context()?;
            Some(served_flags(flags, s.federation().has_links()))
        })
        .ok_or(UpgradeError::NoContext)
}

/// Read the listener context and the tree identity out of the live server
/// under a single lock.
fn capture_upgrade_context(state: &SharedState) -> Result<UpgradeContext, UpgradeError> {
    state
        .with_mut(|s| {
            // Wire ids are interned on first read, and the blob carries only
            // what has one.
            s.intern_upgrade_wires();
            s.lifecycle()
                .upgrade_context()
                .map(|(listener_fd, path, flags)| UpgradeContext {
                    listener_fd,
                    socket_path: path.to_path_buf(),
                    flags: served_flags(flags, s.federation().has_links()),
                    tree_identity: s.assemble_upgrade_blob(listener_fd),
                })
        })
        .ok_or(UpgradeError::NoContext)
}

/// The flags the resumed image must serve: the builder's, plus `--hub` when
/// a config-reload doorbell promoted this server into a hub after boot
/// (phux-lpn7.3), so the re-exec keeps dialing its satellites instead of
/// waiting for the next doorbell.
const fn served_flags(mut flags: RuntimeFlags, promoted_hub: bool) -> RuntimeFlags {
    flags.hub |= promoted_hub;
    flags
}

/// A `--hub` resume validates `[[satellites]]` at startup and exits on a
/// malformed or duplicate entry, after exec has already consumed the running
/// image. The live doorbell only warns and keeps its table, so check here,
/// before anything irreversible. No source (an embedder supplied none) means
/// nothing to re-read.
fn refuse_invalid_hub_registry(
    state: &SharedState,
    flags: &RuntimeFlags,
) -> Result<(), UpgradeError> {
    if !flags.hub {
        return Ok(());
    }
    let Some(source) = state.with(|s| s.federation().source()) else {
        return Ok(());
    };
    source.validate().map_err(UpgradeError::HubRegistry)
}

/// Own the listener identity before awaiting actors. The duplicate, not a
/// raw descriptor owned elsewhere in the runtime, is what crosses exec.
fn dup_listener(listener_fd: RawFd) -> Result<OwnedFd, UpgradeError> {
    // SAFETY: the runtime owns the listening descriptor for its entire serve
    // loop; this borrow lasts only for the dup syscall.
    rustix::io::dup(unsafe { BorrowedFd::borrow_raw(listener_fd) })
        .map_err(|err| UpgradeError::Io(std::io::Error::from(err)))
}

/// Re-read under one lock and require the exact serializable state used to
/// choose actors to still be current, then let each kind write what it cut.
/// A concurrent split/close/focus/name change aborts rather than pairing old
/// handoffs with a new tree.
fn reassemble_unchanged_tree(
    state: &SharedState,
    listener_fd: RawFd,
    inherited_fd: RawFd,
    tree_identity: &StateBlob,
    cuts: &[Box<dyn UpgradeCut>],
) -> Result<StateBlob, UpgradeError> {
    state.with_mut(|s| {
        // Without this, anything new since the capture would be missing
        // from both blobs and look unchanged.
        s.intern_upgrade_wires();
        s.retry_activation_reports();
        if s.has_pending_activation_reports() {
            return Err(UpgradeError::TreeChanged);
        }
        if s.assemble_upgrade_blob(listener_fd) != *tree_identity {
            return Err(UpgradeError::TreeChanged);
        }
        let mut blob = s.with_upgrade_metadata(s.assemble_upgrade_blob(inherited_fd));
        for cut in cuts {
            cut.carry(s, &mut blob)?;
        }
        Ok(blob)
    })
}
