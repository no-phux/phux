//! What an earlier server process left running.

use std::collections::BTreeSet;
use std::time::Duration;

use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use phux_core::ProcIdentity;
use phux_core::block::{BlockKey, Fate, Op, Outcome, RunId};
use phux_resource::proc_query::{has_ended, proc_identity};
use tokio_util::sync::CancellationToken;

use super::host::Host;

/// How long a program that lost its terminal gets to be gone.
const GOING: Duration = Duration::from_millis(500);
/// How long one gets that is asked to stop, as long as a creator has for it.
const STOPS_WITHIN: Duration = Duration::from_millis(1_000);
const LOOK_AGAIN: Duration = Duration::from_millis(20);

/// Settle every run on record that this process did not start, but for those
/// that `go_on` in it. Those that ended with it.
pub(super) async fn settle(
    host: &Host,
    go_on: &BTreeSet<(BlockKey, RunId)>,
) -> Vec<(BlockKey, RunId)> {
    let left = host.with(|server, _| {
        let left = server.known.after_restart(server.id);
        left.filter(|(block, run, _)| !go_on.contains(&(*block, *run)))
            .collect::<Vec<_>>()
    });
    // One wait for all of them: they lost their terminals together.
    let until = tokio::time::Instant::now() + GOING;
    let mut over = Vec::new();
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
                    Op::RunLost { block, run }
                }
            }
        };
        if report(host, &op) && matches!(op, Op::RunEnded { .. }) {
            over.push((block, run));
        }
    }
    over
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

fn is_there(proc: &ProcIdentity) -> bool {
    proc_identity(proc.pid).is_some_and(|now| is_same(&now, proc)) && !has_ended(proc.pid)
}

/// Whether it is the same process, and not another with its number.
fn is_same(now: &ProcIdentity, then: &ProcIdentity) -> bool {
    (now.pid, now.start_raw, now.boot_id) == (then.pid, then.start_raw, then.boot_id)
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
