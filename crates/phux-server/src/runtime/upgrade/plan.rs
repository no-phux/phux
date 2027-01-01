//! A prepared upgrade: the staged handoff, and the exec that consumes it.

use std::os::fd::{BorrowedFd, RawFd};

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
