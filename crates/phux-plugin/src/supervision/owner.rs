use super::ChildPipes;
use std::io;
use std::process::ExitStatus;
use std::sync::Arc;
#[cfg(any(test, target_os = "linux", target_os = "macos"))]
use std::sync::Mutex;
use tokio::process::{Child, Command};

pub(crate) const fn group_supported() -> bool {
    cfg!(any(target_os = "linux", target_os = "macos"))
}

/// A revocable native group witness, created only after `process_group(0)`.
/// Other platforms hold no PID. It cannot signal after disarm, even if a
/// transport retains an Arc past reap.
pub(crate) struct OwnedGroup {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pid: Mutex<Option<nix::unistd::Pid>>,
    #[cfg(test)]
    events: Mutex<Vec<Event>>,
}

impl OwnedGroup {
    fn new(child: &Child) -> io::Result<Self> {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let pid = nix::unistd::Pid::from_raw(
            i32::try_from(
                child
                    .id()
                    .ok_or_else(|| io::Error::other("spawned child has no PID"))?,
            )
            .map_err(io::Error::other)?,
        );
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        let _ = child;
        Ok(Self {
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            pid: Mutex::new(Some(pid)),
            #[cfg(test)]
            events: Mutex::new(Vec::new()),
        })
    }

    pub(crate) fn kill(&self) {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            // Keep the lock across the syscall: concurrent disarm cannot finish
            // while an old transport's numeric signal is still in flight.
            let state = self
                .pid
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(pid) = *state {
                #[cfg(test)]
                self.event(Event::Kill);
                let _ = nix::sys::signal::killpg(pid, nix::sys::signal::Signal::SIGKILL);
            }
            drop(state); // No syscall using the numeric PGID may outlive this lock.
        }
    }

    fn disarm(&self) {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            let mut state = self
                .pid
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.is_some() {
                *state = None;
                drop(state);
                #[cfg(test)]
                self.event(Event::Disarm);
            }
        }
    }
    // No Drop signalling here: an Arc is not an unreaped-child reservation.
}

pub(super) struct OwnedProcess {
    child: Child,
    group: Arc<OwnedGroup>,
    reserved: bool,
    lost: bool,
}

impl OwnedProcess {
    pub(super) async fn spawn(command: &mut Command) -> io::Result<Self> {
        // Only this owner signals on Drop. Tokio must never send a stale direct
        // PID signal after we revoke the reservation or begin the final wait.
        command.kill_on_drop(false);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        command.process_group(0);
        let mut child = command.spawn()?;
        let group = match OwnedGroup::new(&child) {
            Ok(group) => Arc::new(group),
            Err(error) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                return Err(error);
            }
        };
        Ok(Self {
            child,
            group,
            reserved: true,
            lost: false,
        })
    }
    pub(super) fn group(&self) -> Arc<OwnedGroup> {
        self.group.clone()
    }
    pub(super) fn take_pipes(&mut self) -> io::Result<ChildPipes> {
        Ok(ChildPipes {
            stdin: self
                .child
                .stdin
                .take()
                .ok_or_else(|| io::Error::other("missing child stdin"))?,
            stdout: self
                .child
                .stdout
                .take()
                .ok_or_else(|| io::Error::other("missing child stdout"))?,
            stderr: self
                .child
                .stderr
                .take()
                .ok_or_else(|| io::Error::other("missing child stderr"))?,
        })
    }

    pub(super) async fn observe_exit(&mut self) -> io::Result<ExitStatus> {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            self.native_exit().await
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            let result = self.child.wait().await;
            self.disarm();
            result
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    async fn native_exit(&mut self) -> io::Result<ExitStatus> {
        let result = match self.child.id() {
            Some(pid) => super::native_exit::wait(pid).await,
            None => Err(io::Error::from_raw_os_error(nix::libc::ECHILD)),
        };
        if result.as_ref().is_err_and(|error| {
            error.raw_os_error() == Some(nix::libc::ECHILD)
                || error.kind() == io::ErrorKind::InvalidData
        }) {
            // Another waiter/automatic OS reaping violated exclusive ownership.
            // Fail closed: neither group nor direct-PID signals may follow.
            self.lost = true;
            self.disarm();
        }
        result
    }

    pub(super) async fn stop_and_reap(&mut self) -> io::Result<ExitStatus> {
        if self.reserved {
            self.group.kill();
            let _ = self.child.start_kill(); // Sends only; unlike kill().await it DOES NOT reap.
            let _ = self.observe_exit().await;
            self.group.kill(); // Leader is still unreaped, so its PID cannot be reused.
            self.disarm();
        }
        if self.lost {
            return Err(io::Error::other(
                "owned child reservation was lost before cleanup",
            ));
        }
        #[cfg(test)]
        self.group.event(Event::Reap);
        self.child.wait().await // Sole native reap: all group signalling is already disarmed.
    }

    fn disarm(&mut self) {
        self.group.disarm();
        self.reserved = false;
    }
}

impl Drop for OwnedProcess {
    fn drop(&mut self) {
        // Runtime/task abort cannot await. Kill while the owned unreaped child
        // still reserves its identity, then revoke every Arc before Child::drop
        // may hand the leader to Tokio's orphan reaper. Never arm past that point.
        if self.reserved {
            self.group.kill();
            let _ = self.child.start_kill();
            self.group.kill();
        }
        self.disarm();
        #[cfg(test)]
        self.group.event(Event::OwnerDrop);
    }
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    Kill,
    Disarm,
    Reap,
    OwnerDrop,
}
#[cfg(test)]
impl OwnedGroup {
    fn event(&self, event: Event) {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(event);
    }
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[allow(clippy::expect_used)]
mod tests;
