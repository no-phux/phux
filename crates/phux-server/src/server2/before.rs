//! What an earlier server process left running.

use std::collections::BTreeSet;
use std::time::Duration;

use futures_util::future::join_all;
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use phux_core::ProcIdentity;
use phux_core::block::{BlockKey, Fate, Op, Outcome, RunId};
use phux_resource::proc_query::is_there;
use tokio_util::sync::CancellationToken;

use super::again::{self, Ended};
use super::host::{Host, Server};

/// How long a program that lost its terminal gets to be gone.
const GOING: Duration = Duration::from_millis(500);
/// How long one gets that is asked to stop, as long as a creator has for it.
const STOPS_WITHIN: Duration = Duration::from_millis(1_000);
const LOOK_AGAIN: Duration = Duration::from_millis(20);
const LOOK_LATER: Duration = Duration::from_millis(200);

/// What an earlier server process left.
#[derive(Debug, Default)]
pub(super) struct Left {
    /// What ended with it.
    pub ended: Vec<Ended>,
    /// What was still there when nobody waited any longer.
    late: Vec<(BlockKey, RunId, ProcIdentity)>,
}

/// Settle every run on record that this process did not start, but for those
/// that `go_on` in it.
pub(super) async fn settle(host: &Host, go_on: &BTreeSet<(BlockKey, RunId)>) -> Left {
    let left = host.with(|server, _| {
        let left = server.known.after_restart(server.id);
        left.filter(|(block, run, _)| !go_on.contains(&(*block, *run)))
            .collect::<Vec<_>>()
    });
    // One wait for all of them: they lost their terminals together.
    let until = tokio::time::Instant::now() + GOING;
    let mut found = Left::default();
    // What is not on disk yet when the machine fails is settled again.
    host.wait_for_disk(false);
    for (block, run, fate) in left {
        let op = match fate {
            Fate::Stays => continue,
            Fate::Ended => ended(block, run),
            Fate::Lost => Op::RunLost { block, run },
            Fate::Ask(proc) => {
                while is_there(&proc) && tokio::time::Instant::now() < until {
                    tokio::time::sleep(LOOK_AGAIN).await;
                }
                if !is_there(&proc) {
                    ended(block, run)
                } else if host.with(|server, _| server.known.block(block).is_none()) {
                    // Its block is closed, so it was to stop.
                    stop(host.clone(), block, run, proc, true).await;
                    continue;
                } else {
                    found.late.push((block, run, proc));
                    Op::RunLost { block, run }
                }
            }
        };
        if report(host, &op) && matches!(op, Op::RunEnded { .. }) {
            found.ended.push((block, Some(run)));
        }
    }
    host.wait_for_disk(true);
    found
}

impl Left {
    /// Settle what takes its time to end, once it has, as an agent does that
    /// first tidies up. It is started again then, if that `is_wanted`.
    pub(super) async fn late(self, host: &Host, is_wanted: bool) {
        let late = self.late.into_iter();
        join_all(late.map(|(block, run, proc)| async move {
            let is_open = || host.with(|server, _| server.known.is_open(block, run));
            while is_there(&proc) && is_open() {
                tokio::time::sleep(LOOK_LATER).await;
            }
            if is_open() && report(host, &ended(block, run)) && is_wanted {
                again::late(host, block, run).await;
            }
        }))
        .await;
    }
}

/// End what creators of their own have in hand, because this server stops for
/// good. What does not end in time is on record as ended all the same: its
/// creator hears so if it ever comes back.
pub(super) async fn leave(host: &Host, within: Duration) {
    let runs = host.with(|server, _| server.registry.leave());
    let is_open = |server: &Server| {
        let mut runs = runs.iter();
        runs.any(|(block, run)| server.known.is_open(*block, *run))
    };
    host.until(within, |server| !is_open(server)).await;
    for (block, run) in runs {
        if host.with(|server, _| server.known.is_open(block, run)) {
            tracing::warn!(%block, "it was still running when the server ended");
            report(host, &ended(block, run));
        }
    }
}

const fn ended(block: BlockKey, run: RunId) -> Op {
    Op::RunEnded {
        block,
        run,
        outcome: Outcome::Unobserved,
        why: None,
    }
}

fn report(host: &Host, op: &Op) -> bool {
    let done = host.with(|server, now| server.settle(op, Vec::new(), now));
    if let Err(why) = &done {
        // It stays as it was, and is settled at the next start.
        tracing::warn!(%why, ?op, "a run of before can't be settled");
    }
    done.is_ok()
}

/// Stop a program that no creator holds, as a creator would: ask it first,
/// unless it is to be forced, and then make it. Its end is reported once it is
/// certain.
pub(super) async fn stop(host: Host, block: BlockKey, run: RunId, proc: ProcIdentity, force: bool) {
    for force in [force, true] {
        end(&proc, force);
        let until = tokio::time::Instant::now() + STOPS_WITHIN;
        while is_there(&proc) && tokio::time::Instant::now() < until {
            tokio::time::sleep(LOOK_AGAIN).await;
        }
        if !is_there(&proc) {
            // A creator that held it all the same says how it ended itself.
            if host.with(|server, _| server.known.is_open(block, run)) {
                report(&host, &ended(block, run));
            }
            return;
        }
    }
    tracing::warn!(pid = proc.pid, "a program does not stop");
}

/// Ask a program to end, and end it when `over` does not come in time.
pub(super) fn end_within(proc: ProcIdentity, within: Duration, over: CancellationToken) {
    end(&proc, false);
    tokio::task::spawn_local(async move {
        if tokio::time::timeout(within, over.cancelled())
            .await
            .is_err()
        {
            end(&proc, true);
        }
    });
}

/// Ask a program and what it started to end, or end them. Nothing is sent
/// unless it is certain that this is it.
pub(super) fn end(proc: &ProcIdentity, force: bool) {
    if !is_there(proc) || proc.pgid <= 1 {
        return;
    }
    let signal = if force {
        Signal::SIGKILL
    } else {
        Signal::SIGHUP
    };
    if let Err(error) = killpg(Pid::from_raw(proc.pgid), signal) {
        tracing::warn!(%error, pid = proc.pid, "a program can't be stopped");
    }
    if !force {
        // A frozen one would not see it.
        let _ = killpg(Pid::from_raw(proc.pgid), Signal::SIGCONT);
    }
}
