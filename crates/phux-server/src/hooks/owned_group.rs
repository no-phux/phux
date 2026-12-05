//! Keep the spawned leader unreaped until its ordinary descendants are retired.
//! The sole child owner must not poll `wait/try_wait` before calling retire. A zombie
//! still reserves its PID/PGID, so cleanup never targets a reaped/recycled leader.
use std::{io, sync::Arc, time::Duration};

use nix::sys::signal::{Signal, kill, killpg};
use nix::unistd::Pid;
use tokio::sync::Notify;

pub(super) struct OwnedGroup {
    pid: Pid,
    armed: bool,
}

impl OwnedGroup {
    /// The command must have been spawned with `process_group(0)`.
    pub(super) fn new(child: &tokio::process::Child) -> io::Result<Self> {
        let pid = child
            .id()
            .and_then(|pid| i32::try_from(pid).ok())
            .filter(|pid| *pid > 1)
            .ok_or_else(|| io::Error::other("hook has no owned group leader"))?;
        Ok(Self {
            pid: Pid::from_raw(pid),
            armed: true,
        })
    }

    pub(super) async fn wait_exit(&mut self) -> io::Result<()> {
        let notify = Arc::new(Notify::new());
        let watch = crate::plugin_startup::watch_exit(self.pid.as_raw(), &notify);
        while !self.exited()? {
            // Kernel notification normally wakes us without polling. NOTE_EXIT
            // can precede zombie publication; a spent/failed watch needs fallback.
            let delay = if watch.as_ref().is_some_and(|watch| !watch.fired()) {
                Duration::from_secs(1)
            } else {
                Duration::from_millis(10)
            };
            tokio::select! {
                () = notify.notified() => {},
                () = tokio::time::sleep(delay) => {},
            }
        }
        Ok(())
    }

    fn exited(&mut self) -> io::Result<bool> {
        let result = peek_exit(self.pid.as_raw());
        if result.is_err() {
            // ECHILD (or another observation failure) is not cleanup authority.
            self.armed = false;
        }
        result
    }

    pub(super) fn retire(&mut self) -> io::Result<()> {
        if !self.armed {
            return Err(io::Error::other("hook group ownership unavailable"));
        }
        let exited = self.exited()?;
        let group = retire_group(self.pid, exited);
        // The direct child is still ours even if it deliberately changed group.
        // Never signal its new group: that could include unrelated processes.
        // An observed zombie needs no signal (XNU can reject it with EPERM).
        let leader = if exited {
            Ok(())
        } else {
            benign_gone(kill(self.pid, Signal::SIGKILL))
        };
        group.and(leader)
    }

    /// Call immediately after wait returns, with no intervening yield.
    pub(super) const fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for OwnedGroup {
    fn drop(&mut self) {
        if self.armed {
            let _ = self.retire();
        }
    }
}

fn retire_group(pid: Pid, leader_exited: bool) -> io::Result<()> {
    let result = killpg(pid, Signal::SIGKILL);
    #[cfg(target_os = "macos")]
    if result == Err(nix::errno::Errno::EPERM) && leader_exited && no_other_members(pid) {
        // XNU returns EPERM for a group containing only its zombie leader.
        // Ignore it only after positively proving there are no descendants.
        return Ok(());
    }
    #[cfg(not(target_os = "macos"))]
    let _ = leader_exited;
    benign_gone(result)
}

#[cfg(target_os = "macos")]
fn no_other_members(pid: Pid) -> bool {
    const PROC_PGRP_ONLY: u32 = 2; // libproc.h
    let Ok(group) = u32::try_from(pid.as_raw()) else {
        return false;
    };
    // Two slots distinguish our lone zombie from any additional membership.
    // A full/truncated buffer or failed query is NOT proof of retirement.
    let mut members = [0_i32; 2];
    // SAFETY: __error returns this thread's writable errno. proc_listpids writes
    // at most 8 bytes into our 8-byte array, querying only the pinned group.
    let bytes = unsafe {
        *libc::__error() = 0;
        libc::proc_listpids(PROC_PGRP_ONLY, group, members.as_mut_ptr().cast(), 8)
    };
    (bytes == 0 && io::Error::last_os_error().raw_os_error() == Some(0))
        || (bytes == 4 && members[0] == pid.as_raw())
}

fn benign_gone(result: nix::Result<()>) -> io::Result<()> {
    match result {
        Ok(()) | Err(nix::errno::Errno::ESRCH) => Ok(()),
        Err(error) => Err(io::Error::from_raw_os_error(error as i32)),
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn peek_exit(pid: i32) -> io::Result<bool> {
    let id = libc::id_t::try_from(pid).map_err(io::Error::other)?;
    loop {
        // SAFETY: zero is valid for siginfo_t; waitid initializes this owned
        // buffer. P_PID names only our unreaped direct child. WNOWAIT observes
        // exit without releasing the leader's PID or changing its exit status.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        // SAFETY: info is writable and flags request nonblocking, nonreaping
        // observation only. No other owner waits on this child concurrently.
        let result = unsafe {
            libc::waitid(
                libc::P_PID,
                id,
                &raw mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        if result == 0 {
            return Ok(info.si_signo == libc::SIGCHLD);
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn peek_exit(_pid: i32) -> io::Result<bool> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "nonreaping hook supervision unavailable",
    ))
}
