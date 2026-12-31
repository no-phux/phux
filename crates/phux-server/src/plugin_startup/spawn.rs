//! Spawn one sidecar: its own process group, a private umask, a scrubbed
//! environment, and stdio that never touches the server's pipes.

use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use phux_plugin::startup_log;
use tokio::sync::Notify;

use super::exit_watch::{self, ExitWatch};
use super::gate::{ChildEnd, Gate};
use super::plan::StartupSpec;
use super::reap::{self, write_pidfile};

/// Pane and hook identity a server inherits when it was itself started
/// inside a pane or from a hook. Sidecars must not look like that pane.
/// `PHUX_SOCKET` is set explicitly afterwards. `PHUX_TERMINAL_ID` is what a
/// pane child actually receives; `PHUX_PANE` and `PHUX_SESSION` are the
/// names a program might still be carrying.
const SCRUB_ENV: &[&str] = &[
    "PHUX_TERMINAL_ID",
    "PHUX_TERMINAL_SERVER",
    "PHUX_CREATOR_SERVER",
    "PHUX_PANE",
    "PHUX_SESSION",
    "PHUX_WINDOW",
    "PHUX_EVENT",
    "PHUX_EXIT_CODE",
    "PHUX_CLIENT_ID",
    "PHUX_PLUGIN_EVENT_ID",
    "PHUX_AGENT_KIND",
    "PHUX_AGENT_NAME",
    "PHUX_FROM",
    "PHUX_TO",
    "PHUX_BRANCH",
    "PHUX_REPO",
    "PHUX_WORKTREE",
    "PHUX_FOCUS",
];

/// An outer terminal's nested-terminal resume token. A server started inside
/// another terminal's pane must not hand it to a sidecar (OSC 7577).
const OSC7577_TOKEN: &str = "OSC7577_TOKEN";

/// The plugin that a program belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Owner {
    /// Manifest `id`.
    pub(crate) id: String,
    /// Manifest `name`.
    pub(crate) name: String,
    /// Manifest `version`.
    pub(crate) version: String,
    /// The folder with the manifest.
    pub(crate) root: PathBuf,
}

impl Owner {
    /// Have `command` run in the plugin's folder, for the plugin and for no
    /// pane, with a folder under `plugins` for what it keeps.
    pub(crate) fn has(
        &self,
        command: &mut std::process::Command,
        plugins: &Path,
    ) -> io::Result<()> {
        let state = phux_plugin::paths::plugin_state_dir(plugins, &self.id);
        phux_plugin::paths::create_state_dir(&state)?;
        for key in SCRUB_ENV {
            command.env_remove(key);
        }
        for key in crate::upgrade::HANDOFF_ENV_VARS {
            command.env_remove(key);
        }
        command
            .current_dir(&self.root)
            .env_remove(OSC7577_TOKEN)
            .env("PHUX_PLUGIN_ID", &self.id)
            .env("PHUX_PLUGIN_NAME", &self.name)
            .env("PHUX_PLUGIN_VERSION", &self.version)
            .env("PHUX_PLUGIN_ROOT", &self.root)
            .env("PHUX_PLUGIN_STATE", &state)
            .env("PHUX_PLUGIN_STATE_ROOT", &state);
        Ok(())
    }
}

/// A live sidecar. Drop is the last resort: `SIGKILL` the group only when
/// the direct child has not been reaped. `killpg` on a pgid we already
/// waited would hit whatever process reused that group. `kill_on_drop`
/// still kills the direct child if the task is aborted before the wait.
pub(super) struct GroupChild {
    child: tokio::process::Child,
    pgid: i32,
    pub(super) pidfile: PathBuf,
    exit: ChildExit,
    watch: Option<ExitWatch>,
}

/// Distinguishes "still running" from "exited with a code" and "killed by a signal".
enum ChildExit {
    Running,
    /// `None` when the process was killed by a signal.
    Finished(Option<i32>),
}

impl GroupChild {
    /// `true` once the direct child has been waited. Polls every call so a
    /// stop of several children does not stop at the first one still running.
    pub(super) fn poll_reaped(&mut self) -> bool {
        if matches!(self.exit, ChildExit::Finished(_)) {
            return true;
        }
        #[cfg(test)]
        let raw_pid = self.pid();
        match self.child.try_wait() {
            Ok(Some(status)) => {
                // One simulated gap: the watch can fire before `try_wait`
                // observes the exit. The status stays cached, so the next
                // poll still sees it. The pid is captured before `try_wait`
                // because `Child::id` is cleared once the exit is reaped.
                #[cfg(test)]
                if raw_pid.is_some_and(take_deferred_reap) {
                    return false;
                }
                self.exit = ChildExit::Finished(status.code());
                true
            }
            Err(_) => {
                self.exit = ChildExit::Finished(None);
                true
            }
            Ok(None) => false,
        }
    }

    /// The exit code after [`Self::poll_reaped`] has succeeded. `None` when
    /// the process is still running or was killed by a signal.
    pub(super) const fn exit_code(&self) -> Option<i32> {
        match self.exit {
            ChildExit::Finished(code) => code,
            ChildExit::Running => None,
        }
    }

    pub(super) fn signal(&self, signal: i32) {
        reap::signal_group(self.pgid, signal);
    }

    /// `true` while `killpg(pgid, 0)` does not return `ESRCH`.
    pub(super) fn group_exists(&self) -> bool {
        reap::group_exists(self.pgid)
    }

    pub(super) fn pid(&self) -> Option<i32> {
        self.child.id().and_then(|pid| i32::try_from(pid).ok())
    }

    /// `false` when exit notification could not be armed, or the watch has
    /// already fired. A fired watch is spent: `try_wait` can still return
    /// `None` in the gap before the process is a zombie, and the one-shot
    /// registration will not fire again. The supervisor polls those
    /// children on a one-second fallback.
    pub(super) fn has_exit_watch(&self) -> bool {
        self.watch.as_ref().is_some_and(|watch| !watch.fired())
    }
}

/// Test hook: the next `try_wait` that observes `pid` has exited reports
/// "still running" once. The status stays cached on the `Child`.
#[cfg(test)]
pub(super) static DEFER_REAP_PID: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(0);

#[cfg(test)]
fn take_deferred_reap(pid: i32) -> bool {
    DEFER_REAP_PID
        .compare_exchange(
            pid,
            0,
            std::sync::atomic::Ordering::Relaxed,
            std::sync::atomic::Ordering::Relaxed,
        )
        .is_ok()
}

impl Drop for GroupChild {
    fn drop(&mut self) {
        // `poll_reaped` records a child that already exited. Signaling its
        // process group after that races a reused pgid.
        if matches!(self.exit, ChildExit::Finished(_)) || self.poll_reaped() {
            let _ = std::fs::remove_file(&self.pidfile);
            return;
        }
        self.signal(libc::SIGKILL);
    }
}

/// Create `path` (and missing parents) mode `0700`.
pub(super) fn create_dir_private(path: &Path) -> io::Result<()> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(startup_log::STATE_DIR_MODE)
        .create(path)
}

struct PreparedIo {
    pidfile: PathBuf,
    plugin_state: PathBuf,
    log: File,
    null: File,
}

fn prepare_io(spec: &StartupSpec, state_dir: &Path, plugins: &Path) -> io::Result<PreparedIo> {
    let log_path = startup_log::log_path(state_dir, &spec.plugin_id, &spec.startup_id);
    // SAFETY: `getpid` reads this process's pid.
    let server_pid = unsafe { libc::getpid() };
    let pidfile = startup_log::pid_path(state_dir, &spec.plugin_id, &spec.startup_id, server_pid);
    let plugin_state = startup_log::state_dir(plugins, &spec.plugin_id, &spec.startup_id);
    if let Some(parent) = log_path.parent() {
        create_dir_private(parent)?;
    }
    create_dir_private(&plugin_state)?;
    Ok(PreparedIo {
        pidfile,
        plugin_state,
        log: open_append(&log_path)?,
        null: File::open("/dev/null")?,
    })
}

/// Fork `spec` as a process-group leader. Its log and pidfile go under
/// `state_dir`, and what it keeps itself under `plugins`.
pub(super) fn spawn_child(
    spec: &StartupSpec,
    socket: &Path,
    state_dir: &Path,
    plugins: &Path,
    exited: &Arc<Notify>,
) -> io::Result<GroupChild> {
    let Some(program) = spec.command.first() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "startup command is empty",
        ));
    };
    let PreparedIo {
        pidfile,
        plugin_state,
        log,
        null,
    } = prepare_io(spec, state_dir, plugins)?;
    let log_fd = log.as_raw_fd();
    let null_fd = null.as_raw_fd();

    let mut cmd = tokio::process::Command::new(program);
    cmd.args(spec.command.iter().skip(1))
        .kill_on_drop(true)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    spec.owner().has(cmd.as_std_mut(), plugins)?;
    cmd.env("PHUX_SOCKET", socket)
        .env("PHUX_PLUGIN_STATE", &plugin_state);
    // Captured before `fork`. The child compares `getppid` to this value,
    // which is correct when the server is pid 1 or a subreaper reparents it.
    // SAFETY: `getpid` reads this process's pid.
    let parent_pid = unsafe { libc::getpid() };
    let gate = Gate::new()?;
    let gate_end = gate.child_end();
    // SAFETY: `pre_exec` runs in the forked child before `exec`, on the
    // thread that called `spawn`. The body only uses async-signal-safe
    // calls (`umask`, `prctl`, `getppid`, `raise`, `dup2`, `close_range`,
    // `fcntl`, `getdtablesize`, and the gate's `getpid`, `write`, `read`,
    // `close`). `log` and `null` stay open in the parent
    // until `spawn` returns, so the raw fds are still valid in the child.
    // See [`child_prelude`] for why `PR_SET_PDEATHSIG` is only safe here.
    unsafe {
        cmd.pre_exec(move || child_prelude(parent_pid, null_fd, log_fd, gate_end));
    }
    // The pidfile is written while the child waits at the gate, so a
    // `SIGKILL` of the server can never leave a running, unrecorded sidecar.
    let spawned = gate.run(
        || cmd.spawn(),
        |pid| {
            if let Err(err) = write_pidfile(&pidfile, pid, process_group(pid)) {
                tracing::warn!(
                    pid,
                    error = %err,
                    "startup: could not write the pidfile; a later start cannot reap this sidecar"
                );
            }
        },
    );
    drop(log);
    drop(null);
    let child = spawned.inspect_err(|_| {
        let _ = std::fs::remove_file(&pidfile);
    })?;
    let Some(raw_pid) = child.id() else {
        return Err(io::Error::other("startup child has no pid"));
    };
    let Ok(pid) = i32::try_from(raw_pid) else {
        return Err(io::Error::other("startup pid does not fit i32"));
    };
    let group = process_group(pid);
    Ok(GroupChild {
        child,
        pgid: group,
        pidfile,
        exit: ChildExit::Running,
        watch: exit_watch::watch_exit(pid, exited),
    })
}

fn process_group(pid: i32) -> i32 {
    // SAFETY: `pid` is a child this process just spawned. `getpgid` reads
    // its group; a failure falls back to the pid, which `process_group(0)`
    // made the leader.
    let group = unsafe { libc::getpgid(pid) };
    if group > 1 { group } else { pid }
}

fn open_append(path: &Path) -> io::Result<File> {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(startup_log::LOG_FILE_MODE)
        .open(path)
}

/// Child-side setup. Runs after `fork` and before `exec`.
///
/// `PR_SET_PDEATHSIG` is delivered when the parent *thread* exits, not when
/// `execve` replaces the process image. That is safe only because sidecars
/// are spawned from the server's long-lived `LocalSet` thread
/// (`Command::spawn` forks on the caller, and this task is `spawn_local`
/// there) and are stopped before upgrade calls `execve`. Do not move this
/// spawn onto a short-lived thread or a worker pool: the sidecar would be
/// signaled when that thread ended, and an upgrade that skipped the stop
/// would leave it running with no supervisor.
fn child_prelude(parent_pid: i32, null_fd: i32, log_fd: i32, gate: ChildEnd) -> io::Result<()> {
    // SAFETY: this runs in the single-threaded child immediately after
    // fork. Every call below is async-signal-safe.
    unsafe {
        libc::umask(0o077);
        arm_parent_death_signal(parent_pid);
        if libc::dup2(null_fd, 0) < 0 || libc::dup2(log_fd, 1) < 0 || libc::dup2(log_fd, 2) < 0 {
            return Err(io::Error::last_os_error());
        }
        super::cloexec::mark_cloexec_above_stderr();
        gate.wait()
    }
}

/// Linux only. macOS has no `PR_SET_PDEATHSIG`; orphan reap covers it.
///
/// # Safety
///
/// Caller is `child_prelude`, in the forked child. `parent_pid` is the
/// pid captured in the parent before `fork`.
#[cfg(target_os = "linux")]
unsafe fn arm_parent_death_signal(parent_pid: i32) {
    // SAFETY: caller is `child_prelude`, in the forked child.
    unsafe {
        libc::prctl(
            libc::PR_SET_PDEATHSIG,
            libc::SIGTERM as libc::c_ulong,
            0,
            0,
            0,
        );
        // The parent can die between fork and prctl. `getppid() == 1` is
        // the wrong check: a pid-1 server is still our parent, and a
        // subreaper is not pid 1. Compare against the pid captured before
        // the fork.
        if parent_died_before_pdeathsig(parent_pid, libc::getppid()) {
            libc::raise(libc::SIGTERM);
        }
    }
}

/// `true` when `ppid` is no longer the parent captured before `fork`.
///
/// A pid-1 server is still the parent when `ppid` equals that captured
/// pid. A subreaper that adopted the child after the real parent died has
/// some other pid, not necessarily 1.
#[cfg(target_os = "linux")]
const fn parent_died_before_pdeathsig(parent_pid: i32, ppid: i32) -> bool {
    ppid != parent_pid
}

#[cfg(not(target_os = "linux"))]
const fn arm_parent_death_signal(_parent_pid: i32) {}

#[cfg(test)]
#[allow(
    clippy::print_stderr,
    reason = "tests; a skipped pid-namespace check must say why"
)]
mod tests;
