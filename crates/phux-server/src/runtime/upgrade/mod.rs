//! Graceful-upgrade orchestration (ADR-0032): build the handoff blob, clear
//! `FD_CLOEXEC` on inherited descriptors, validate the binary, and re-exec it
//! as `server --resume <fd>` with the effective runtime flags.
//! [`prepare_upgrade`] is reversible; [`UpgradePlan::exec`] is not, and the
//! caller acks the client between the two.

use std::ffi::OsString;
use std::io::{Seek, SeekFrom, Write};
use std::os::fd::{AsRawFd, BorrowedFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use futures_util::future::join_all;

use super::RuntimeFlags;
pub(crate) mod kinds;
use crate::runtime::upgrade::kinds::UpgradeCut;
use crate::state::SharedState;
use crate::upgrade::blob::StateBlob;

#[cfg(test)]
mod tests;
pub(super) mod validate;

pub(super) use validate::{InheritedUpgradeEnv, cleanup_executable_snapshot};
use validate::{
    PinnedExecutable, clear_inherited_cloexec, pin_validated_executable, preflight_blob,
};

const PANE_HANDOFF_TIMEOUT: Duration = Duration::from_secs(2);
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
    /// A live pane actor did not return the handoff required to preserve it.
    #[error("pane {pane:?} did not provide an upgrade handoff: {reason}")]
    PaneHandoff {
        /// The pane whose actor failed to answer.
        pane: phux_core::ids::ResourceId,
        /// What went wrong after the actor accepted the request.
        reason: &'static str,
    },
    /// The live session tree changed while the upgrade was being prepared.
    #[error("server state changed while preparing the upgrade; retry the upgrade")]
    TreeChanged,
    /// A pane in the tree has an exited engine its exit watcher has not
    /// reaped yet. Same class as [`Self::TreeChanged`]: the reap is imminent.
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
    /// All pane actors share one bounded preparation window.
    #[error("pane upgrade handoffs did not complete within the aggregate deadline")]
    HandoffDeadline,
    /// SDK-owned streams are part of a durable provider session, so unlike
    /// optional attached streams they may never be dropped at an upgrade cut.
    #[error("native agent {agent:?} did not provide its mandatory upgrade cut")]
    NativeAgentHandoff {
        agent: phux_protocol::ids::ResourceId,
    },
}

/// Restores the exact descriptor flags if preparation or `exec` returns.
struct FdFlagsGuard {
    originals: Vec<(RawFd, rustix::io::FdFlags)>,
}

impl FdFlagsGuard {
    const fn new() -> Self {
        Self {
            originals: Vec::new(),
        }
    }

    fn clear_cloexec(&mut self, fd: RawFd) -> std::io::Result<()> {
        use rustix::io::{FdFlags, fcntl_getfd, fcntl_setfd};

        // SAFETY: callers keep every descriptor open until this guard drops;
        // borrowing it does not transfer ownership.
        let borrowed = unsafe { BorrowedFd::borrow_raw(fd) };
        let flags = fcntl_getfd(borrowed)?;
        self.originals.push((fd, flags));
        fcntl_setfd(borrowed, flags.difference(FdFlags::CLOEXEC))?;
        Ok(())
    }
}

impl Drop for FdFlagsGuard {
    fn drop(&mut self) {
        use rustix::io::fcntl_setfd;

        for &(fd, flags) in self.originals.iter().rev() {
            // SAFETY: `UpgradePlan` keeps its blob file open and the server
            // retains ownership of listener/pane descriptors on failure.
            let borrowed = unsafe { BorrowedFd::borrow_raw(fd) };
            let _ = fcntl_setfd(borrowed, flags);
        }
    }
}

/// A validated, ready-to-`exec` upgrade. Holds the open blob temp file so its
/// fd stays valid until the re-exec consumes it.
pub(super) struct UpgradePlan {
    executable: PinnedExecutable,
    blob_fd: RawFd,
    socket_path: PathBuf,
    /// Re-emitted on the resume argv.
    flags: RuntimeFlags,
    fd_flags: FdFlagsGuard,
    _blob_file: std::fs::File,
    _listener_fd: OwnedFd,
    /// Each carried delegated socket's duplicated listener (ADR-0163 §5).
    _delegated_listeners: Vec<OwnedFd>,
    carried: Carried,
    /// Each kind's cut, holding what crosses until exec. Lifted only if
    /// `exec` returns, so the old image keeps serving.
    cuts: Vec<Box<dyn UpgradeCut>>,
}

/// The records the blob's panes and sessions name. The resumed image reads
/// them from the store and cannot start when one is gone, so none may go
/// between the blob and the exec.
struct Carried {
    panes: Vec<phux_core::ResourceKey>,
    sessions: Vec<phux_core::SessionKey>,
}

impl Carried {
    fn of(blob: &StateBlob) -> Self {
        Self {
            panes: blob.panes.iter().filter_map(|pane| pane.key).collect(),
            sessions: blob.sessions.iter().filter_map(|s| s.key).collect(),
        }
    }

    fn require(&self, state: &SharedState) -> Result<(), UpgradeError> {
        let intact = state.with(|s| {
            self.panes.iter().all(|key| s.org().resource(key).is_some())
                && self
                    .sessions
                    .iter()
                    .all(|key| s.org().session(key).is_some())
        });
        intact.then_some(()).ok_or(UpgradeError::TreeChanged)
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
    crate::plugin_startup::pause(state).await;
    match prepare_upgrade_inner(state).await {
        Ok(plan) => Ok(plan),
        Err(err) => {
            crate::plugin_startup::resume(state);
            Err(err)
        }
    }
}

async fn prepare_upgrade_inner(state: &SharedState) -> Result<UpgradePlan, UpgradeError> {
    validate_upgrade_org(state)?;
    let mut cuts = crate::runtime::upgrade::kinds::begin(state).ok_or(UpgradeError::TreeChanged)?;
    let UpgradeContext {
        listener_fd,
        socket_path,
        flags,
        tree_identity,
    } = capture_upgrade_context(state)?;
    let staged: Result<_, UpgradeError> = async {
        // No await since the capture: each kind chooses what it carries
        // from the same tree.
        let cutting: Vec<_> = cuts
            .iter_mut()
            .map(|cut| cut.cut(state, PANE_HANDOFF_TIMEOUT))
            .collect();
        refuse_invalid_hub_registry(state, &flags)?;
        let listener = dup_listener(listener_fd)?;
        join_all(cutting)
            .await
            .into_iter()
            .collect::<Result<(), _>>()?;
        let blob = reassemble_unchanged_tree(
            state,
            listener_fd,
            listener.as_raw_fd(),
            &tree_identity,
            &cuts,
        )?;
        let (blob, delegated_listeners) = super::delegation::carry_delegations(state, blob)?;

        let mut blob_file = stage_blob_file(&blob)?;
        let blob_fd = blob_file.as_raw_fd();
        let executable = pin_validated_executable(flags.upgrade_source_exe.as_deref())?;
        preflight_blob(&executable.path, &mut blob_file)?;
        // The preflight held this thread, so timers that came due meanwhile
        // (a held close running out) have not fired. Let them, while the
        // caller can still be told to retry.
        tokio::time::sleep(Duration::from_millis(1)).await;
        // Handoffs and candidate probes yield or run subprocesses. A different
        // connection may have written since the initial validation.
        validate_upgrade_org(state)?;
        let carried = Carried::of(&blob);
        carried.require(state)?;
        let fd_flags = clear_inherited_cloexec(blob_fd, listener_fd, &blob, &cuts)?;
        Ok((
            listener,
            blob_file,
            blob_fd,
            executable,
            fd_flags,
            delegated_listeners,
            carried,
        ))
    }
    .await;

    let (listener, blob_file, blob_fd, executable, fd_flags, delegated_listeners, carried) =
        match staged {
            Ok(parts) => parts,
            Err(error) => {
                // Await responsive actors before reporting the failure (#1035).
                // Drop retains responsibility for actors that miss rollback's
                // deadline, including ones that never answered their initial cut.
                lift(&mut cuts).await;
                return Err(error);
            }
        };

    Ok(UpgradePlan {
        executable,
        blob_fd,
        socket_path,
        flags,
        fd_flags,
        _blob_file: blob_file,
        _listener_fd: listener,
        _delegated_listeners: delegated_listeners,
        carried,
        cuts,
    })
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

/// Stage the blob in an anonymous temp file (auto-removed on close), rewound
/// so the resumed image reads from the start.
fn stage_blob_file(blob: &StateBlob) -> Result<std::fs::File, UpgradeError> {
    let mut blob_file = tempfile::tempfile()?;
    blob_file.write_all(&blob.to_bytes()?)?;
    blob_file.seek(SeekFrom::Start(0))?;
    Ok(blob_file)
}

impl UpgradePlan {
    /// Re-exec the new binary with [`resume_args`], replacing this process.
    /// Returns only on failure, after restoring descriptor flags and awaiting
    /// the same bounded stream rollback as a failed preparation.
    pub(super) async fn exec(mut self, state: &SharedState) -> std::io::Error {
        let error = self.try_exec(state);
        drop(self.fd_flags);
        lift(&mut self.cuts).await;
        error
    }

    fn try_exec(&self, state: &SharedState) -> std::io::Error {
        let exe = match self.executable.exec_path() {
            Ok(path) => path.to_path_buf(),
            Err(err) => return err,
        };
        // The caller awaited the acknowledgement after preparation. Recheck
        // now too, before releasing anything or invoking the irreversible exec.
        if let Err(error) = validate_upgrade_org(state).and_then(|()| self.carried.require(state)) {
            return std::io::Error::new(std::io::ErrorKind::InvalidData, error);
        }
        let mut command = Command::new(&exe);
        if let Some(level) = self.flags.log_level {
            command.env(phux_resource::handoff_env::LOG_LEVEL_ENV, level.to_string());
        }
        if let Some(statuses) = crate::runtime::privacy::at_start_env() {
            command.env(phux_resource::handoff_env::PRIVACY_AT_START_ENV, statuses);
        }
        command
            .env(UPGRADE_SOURCE_EXE, &self.executable.source_path)
            .env(UPGRADE_SNAPSHOT_DIR, self.executable.dir.path())
            .args(resume_args(
                self.blob_fd,
                &self.socket_path,
                self.flags.clone(),
            ));
        // The inhibitor watches this pid, which `execve` keeps: it would
        // outlive the image that could stop it.
        crate::keep_awake::release();
        command.exec()
    }
}

/// The re-exec argv (after argv0): `server --resume <blob_fd> --socket
/// <path>` plus one entry per applied runtime flag.
fn resume_args(blob_fd: RawFd, socket_path: &Path, flags: RuntimeFlags) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        OsString::from("server"),
        OsString::from("--resume"),
        OsString::from(blob_fd.to_string()),
        OsString::from("--socket"),
        socket_path.into(),
    ];
    if let Some(addr) = flags.ws_addr {
        args.push(OsString::from("--listen"));
        args.push(OsString::from(addr.to_string()));
    }
    if let Some(addr) = flags.quic_addr {
        args.push(OsString::from("--quic"));
        args.push(OsString::from(addr.to_string()));
    }
    if let Some(relay) = flags.connect {
        args.push(OsString::from("--connect"));
        args.push(OsString::from(relay));
    }
    if flags.hub {
        args.push(OsString::from("--hub"));
    }
    if let Some(path) = flags.autosave {
        args.push(OsString::from("--autosave"));
        args.push(path.into_os_string());
    }
    if let Some(idle) = flags.exit_after_idle {
        // Whole seconds, rounded up: never `--exit-after-idle 0`.
        let secs = idle.as_secs() + u64::from(idle.subsec_nanos() > 0);
        args.push(OsString::from("--exit-after-idle"));
        args.push(OsString::from(secs.to_string()));
    }
    args
}
