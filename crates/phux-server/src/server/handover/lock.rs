//! The lock of the store, which goes from one program to the next and is free at
//! no moment.

use std::io;
use std::os::fd::OwnedFd;
use std::process::Command;

use phux_resource::handoff_env::STORE_LOCK_ENV;

use super::Again;
use super::before::inherited;
use crate::runtime::upgrade::FdFlagsGuard;
use crate::server::host::Host;

/// Leave it open for what `command` starts, as long as this is kept. To be called
/// last: whatever else is started meanwhile has the lock as long as it runs.
pub(super) fn leave_open(host: &Host, command: &mut Command) -> io::Result<FdFlagsGuard> {
    let lock = host.with(|server, _| server.registry.keep_mut().lock());
    let lock = lock.map_err(io::Error::other)?;
    let mut open = FdFlagsGuard::new();
    open.clear_cloexec(lock)?;
    command.env(STORE_LOCK_ENV, lock.to_string());
    Ok(open)
}

impl Again {
    /// The one that the server before left open, if it did. To be asked once.
    pub(in crate::server) fn store_lock(&self) -> Option<OwnedFd> {
        inherited(self.env.store_lock?).ok()
    }
}
