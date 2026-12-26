//! A prepared upgrade: the staged handoff, and the exec that consumes it.

use std::ffi::OsString;
use std::io::{Seek as _, SeekFrom, Write as _};
use std::os::fd::{AsRawFd as _, BorrowedFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::kinds::UpgradeCut;
use super::validate::{PinnedExecutable, clear_inherited_cloexec};
use super::{
    RuntimeFlags, UPGRADE_SNAPSHOT_DIR, UPGRADE_SOURCE_EXE, UpgradeError, gate, lift,
    reassemble_unchanged_tree, validate_upgrade_org,
};
use crate::state::SharedState;
use crate::upgrade::blob::StateBlob;

/// Restores the exact descriptor flags if preparation or `exec` returns.
#[derive(Debug)]
pub(crate) struct FdFlagsGuard {
    originals: Vec<(RawFd, rustix::io::FdFlags)>,
}

impl FdFlagsGuard {
    pub(crate) const fn new() -> Self {
        Self {
            originals: Vec::new(),
        }
    }

    pub(crate) fn clear_cloexec(&mut self, fd: RawFd) -> std::io::Result<()> {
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
        self.restore();
    }
}

impl FdFlagsGuard {
    /// Put every flag back now; dropping does nothing more.
    pub(super) fn restore(&mut self) {
        use rustix::io::fcntl_setfd;

        for (fd, flags) in self.originals.drain(..).rev() {
            // SAFETY: `UpgradePlan` keeps its blob file open and the server
            // retains ownership of listener/pane descriptors on failure.
            let borrowed = unsafe { BorrowedFd::borrow_raw(fd) };
            let _ = fcntl_setfd(borrowed, flags);
        }
    }
}

/// A validated, ready-to-`exec` upgrade. Clients' frames are held from its
/// capture until it execs or drops.
pub(in crate::runtime) struct UpgradePlan {
    pub(super) executable: PinnedExecutable,
    pub(super) socket_path: PathBuf,
    /// Re-emitted on the resume argv.
    pub(super) flags: RuntimeFlags,
    pub(super) listener_fd: RawFd,
    pub(super) listener: OwnedFd,
    pub(super) staged: Staged,
    /// Each kind's cut, holding what crosses until exec. Lifted only if
    /// `exec` returns, so the old image keeps serving.
    pub(super) cuts: Vec<Box<dyn UpgradeCut>>,
    pub(super) held: gate::Closed,
}

/// The handoff as it stands on disk, ready to be inherited: the blob, its
/// open temp file, and the descriptors it names.
pub(super) struct Staged {
    pub(super) blob: StateBlob,
    /// Whether the file, unlike `blob`, has a waiting close in it.
    closes: bool,
    pub(super) fd_flags: FdFlagsGuard,
    pub(super) file: std::fs::File,
    /// Each carried delegated socket's duplicated listener (ADR-0163 §5).
    _delegated_listeners: Vec<OwnedFd>,
}

impl Staged {
    /// Stage `blob`. The file is anonymous, removed on close, and rewound so
    /// the resumed image reads from the start.
    pub(super) fn write(
        state: &SharedState,
        listener_fd: RawFd,
        blob: StateBlob,
        cuts: &[Box<dyn UpgradeCut>],
    ) -> Result<Self, UpgradeError> {
        let (mut carried, delegated_listeners) =
            crate::runtime::delegation::carry_delegations(state, blob.clone())?;
        carried.held_closes = state.with(crate::runtime::undo_close::carry);
        let mut file = tempfile::tempfile()?;
        file.write_all(&carried.to_bytes()?)?;
        file.seek(SeekFrom::Start(0))?;
        let closes = !carried.held_closes.is_empty();
        let fd_flags = clear_inherited_cloexec(file.as_raw_fd(), listener_fd, &carried, cuts)?;
        Ok(Self {
            blob,
            closes,
            fd_flags,
            file,
            _delegated_listeners: delegated_listeners,
        })
    }
}

/// The handoff again, just before the exec, from the tree as it is now. The
/// acknowledgement yielded, so a pane may have exited or a close run out: it
/// leaves the blob, as anything else that changed is carried as changed. A
/// pane no cut covers cannot cross, and calls the exec off.
fn reassemble_current_tree(
    state: &SharedState,
    listener_fd: RawFd,
    inherited_fd: RawFd,
    staged: &StateBlob,
    cuts: &[Box<dyn UpgradeCut>],
) -> Result<StateBlob, UpgradeError> {
    let current = state.with_mut(|s| {
        s.intern_upgrade_wires();
        s.assemble_upgrade_blob(listener_fd)
    });
    let cut = crate::state::upgrade_blob::live_pane_wires(staged);
    if !crate::state::upgrade_blob::live_pane_wires(&current).is_subset(&cut) {
        return Err(UpgradeError::TreeChanged);
    }
    reassemble_unchanged_tree(state, listener_fd, inherited_fd, &current, cuts)
}

impl UpgradePlan {
    /// Re-exec the new binary with [`resume_args`], replacing this process.
    /// Returns only on failure, after restoring descriptor flags and awaiting
    /// the same bounded stream rollback as a failed preparation. Held client
    /// frames go through then.
    pub(in crate::runtime) async fn exec(mut self, state: &SharedState) -> std::io::Error {
        let error = self.try_exec(state);
        drop(self.staged);
        lift(&mut self.cuts).await;
        drop(self.held);
        error
    }

    fn try_exec(&mut self, state: &SharedState) -> std::io::Error {
        let exe = match self.executable.exec_path() {
            Ok(path) => path.to_path_buf(),
            Err(err) => return err,
        };
        // The caller awaited the acknowledgement after preparation. Recheck
        // now too, before releasing anything or invoking the irreversible exec.
        if let Err(error) = validate_upgrade_org(state).and_then(|()| self.restage(state)) {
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
                self.staged.file.as_raw_fd(),
                &self.socket_path,
                self.flags.clone(),
            ));
        // The inhibitor watches this pid, which `execve` keeps: it would
        // outlive the image that could stop it.
        crate::keep_awake::release();
        command.exec()
    }

    /// Stage the handoff again when anything it carries changed since. A close
    /// always did: it has less time left, or is undone, which no record shows.
    pub(super) fn restage(&mut self, state: &SharedState) -> Result<(), UpgradeError> {
        let blob = reassemble_current_tree(
            state,
            self.listener_fd,
            self.listener.as_raw_fd(),
            &self.staged.blob,
            &self.cuts,
        )?;
        let closes = !state.with(crate::runtime::undo_close::carry).is_empty();
        if blob != self.staged.blob || self.staged.closes || closes {
            self.staged.fd_flags.restore();
            self.staged = Staged::write(state, self.listener_fd, blob, &self.cuts)?;
        }
        Ok(())
    }
}

/// The re-exec argv (after argv0): `server --resume <blob_fd> --socket
/// <path>` plus one entry per applied runtime flag.
pub(super) fn resume_args(
    blob_fd: RawFd,
    socket_path: &Path,
    flags: RuntimeFlags,
) -> Vec<OsString> {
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
