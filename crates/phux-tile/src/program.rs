//! A program and all that it started, which end together.

use std::process::ExitStatus;
use std::time::Duration;

use rustix::process::{Pid, Signal, kill_process, kill_process_group};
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

    /// Ask the program to end, and end all of it once it did or this passed.
    /// So it can take away what it left outside of its folder.
    pub async fn end(&mut self, within: Duration) -> Option<ExitStatus> {
        let id = self.child.id().and_then(|id| i32::try_from(id).ok());
        if let Some(id) = id.and_then(Pid::from_raw) {
            // One that is gone need not be asked.
            let _ = kill_process(id, Signal::TERM);
        }
        // Waiting would close it, and that may say that nobody is here any more.
        let input = self.child.stdin.take();
        let ended = self.wait(within).await;
        drop(input);
        ended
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

#[cfg(test)]
mod tests {
    use std::process::Stdio;

    use super::*;

    #[tokio::test]
    async fn a_program_takes_its_things_away_before_it_ends() -> std::io::Result<()> {
        // It dies at once when its input breaks, as a screen does.
        let script = "trap 'sleep 0.2; exit 7' TERM; echo; (read -r _; kill -KILL 0) <&3 & \
                      while :; do sleep 0.01; done";
        let mut command = Command::new("/bin/sh");
        command.args(["-c", &format!("exec 3<&0; {script}")]);
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut program = Program::start(&mut command)?;
        let mut says = program
            .child()
            .stdout
            .take()
            .ok_or(std::io::ErrorKind::BrokenPipe)?;
        let mut line = [0];
        tokio::io::AsyncReadExt::read_exact(&mut says, &mut line).await?;
        let ended = program.end(Duration::from_secs(10)).await;
        assert_eq!(ended.and_then(|status| status.code()), Some(7));
        Ok(())
    }
}
