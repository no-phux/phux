//! A program and all that it started, which end together.

use std::process::ExitStatus;
use std::time::Duration;

use rustix::process::{Pid, Signal, kill_process_group};
use tokio::process::{Child, Command};

/// A program that leads a group of its own.
#[derive(Debug)]
pub struct Program {
    child: Child,
    group: Option<Pid>,
}

impl Program {
    /// Start `command` in a group of its own.
    ///
    /// # Errors
    ///
    /// It cannot be started.
    pub fn start(command: &mut Command) -> std::io::Result<Self> {
        let child = command.process_group(0).kill_on_drop(true).spawn()?;
        let group = child.id().and_then(|id| i32::try_from(id).ok());
        let group = group.and_then(Pid::from_raw);
        Ok(Self { child, group })
    }

    /// Start another one in this group, which ends with it.
    ///
    /// # Errors
    ///
    /// It cannot be started, or the group has ended.
    pub fn joins(&self, command: &mut Command) -> std::io::Result<Child> {
        let group = self.group.ok_or(std::io::ErrorKind::NotFound)?;
        command.process_group(group.as_raw_nonzero().get()).spawn()
    }

    /// The program itself, for its pipes.
    pub const fn child(&mut self) -> &mut Child {
        &mut self.child
    }

    /// Wait until it ended by itself, or end it. The rest of it ends as well.
    pub async fn wait(&mut self, within: Duration) -> Option<ExitStatus> {
        let ended = tokio::time::timeout(within, self.child.wait()).await;
        self.kill();
        match ended {
            Ok(ended) => ended.ok(),
            Err(_) => self.child.wait().await.ok(),
        }
    }

    /// End all of it now.
    pub fn kill(&mut self) {
        // Its number may be another's once it was let go of.
        if let Some(group) = self.group.take() {
            // None of them may be left.
            let _ = kill_process_group(group, Signal::KILL);
        }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        self.kill();
    }
}
