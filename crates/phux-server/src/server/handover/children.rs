//! What the program before started and did not see end: the ssh of each linked
//! computer, or a program that a thread of it waited for.
//!
//! The process stays their parent, and what only that program knew of them is
//! gone. Unless this one waits for them, each stays in the list of processes
//! until the server ends.

use std::collections::BTreeSet;

use rustix::process::{Pid, WaitOptions, waitpid};
use tokio::signal::unix::{SignalKind, signal};

/// Wait for each of `children` but those that are `known`: whoever goes on with
/// one of these waits for it, and has to hear how it ended.
pub(super) async fn wait_for(children: Vec<i32>, known: BTreeSet<i32>) {
    let others = children.into_iter().filter(|pid| !known.contains(pid));
    let mut left: Vec<Pid> = others.filter_map(Pid::from_raw).collect();
    // Before the first look, so that no end comes between.
    let mut ended = match signal(SignalKind::child()) {
        Ok(ended) => ended,
        Err(why) => {
            tracing::warn!(%why, "nobody waits for what the server before started");
            return;
        }
    };
    loop {
        left.retain(|pid| matches!(waitpid(Some(*pid), WaitOptions::NOHANG), Ok(None)));
        if left.is_empty() || ended.recv().await.is_none() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};
    use std::time::Duration;

    use rustix::io::Errno;
    use rustix::process::{Pid, WaitOptions, waitpid};

    use super::wait_for;

    #[tokio::test]
    async fn only_who_goes_on_with_a_child_hears_how_it_ended()
    -> Result<(), Box<dyn std::error::Error>> {
        let start = |program: &str| {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", program]).stdin(Stdio::piped()).spawn()
        };
        let mut known = start("exit 7")?;
        let ended = start("exit 1")?;
        // It runs until its input ends.
        let mut runs = start("read -r x")?;
        let input = runs.stdin.take();
        let ids = [&known, &ended, &runs].map(|child| child.id().cast_signed());
        let all = phux_resource::proc_query::children();
        assert!(ids.iter().all(|id| all.contains(id)), "{ids:?} {all:?}");

        let waits = wait_for(ids.to_vec(), [ids[0]].into());
        tokio::pin!(waits);
        let early = tokio::time::timeout(Duration::from_millis(100), &mut waits);
        assert!(early.await.is_err(), "one still runs");
        drop(input);
        tokio::time::timeout(Duration::from_secs(20), waits).await?;
        for id in &ids[1..] {
            let left = waitpid(Pid::from_raw(*id), WaitOptions::NOHANG);
            assert_eq!(left.err(), Some(Errno::CHILD));
        }
        assert_eq!(known.wait()?.code(), Some(7));
        Ok(())
    }
}
