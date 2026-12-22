//! What only a memory of the whole history can judge: retries, numbers that
//! never come back, and what a restart decides.

use phux_core::InstanceId;
use phux_core::block::{Applied, BlockKey, EndsWith, Fate, Home, Refusal, RunId, RunState};

use super::super::machine::Machine;
use super::view::{View, is_live};
use super::{Faults, hold};

pub fn remember(machine: &mut Machine, before: &View, after: &View, out: &mut Faults) {
    for block in after.blocks.values() {
        let own = *machine.aliases.entry(block.alias).or_insert(block.key);
        hold(
            out,
            own == block.key,
            "a number is never given out twice",
            || format!("{:?} was {own:?}, is {:?}", block.alias, block.key),
        );
        let was = before.blocks.get(&block.key);
        let was = was.and_then(|was| was.run.as_ref()).map(|run| run.id);
        let is = block.run.as_ref().map(|run| run.id);
        // Another host numbers the runs of its own blocks.
        let Some(is) = is.filter(|is| block.home == Home::Here && Some(*is) != was) else {
            continue;
        };
        // Once a run is known to be over, nobody has a word left to say about
        // it, and a block without an id of its own may count from one again.
        let settled = was.is_none() && !before.stops.contains_key(&(block.key, is));
        hold(
            out,
            machine.runs.insert((block.key, is)) || (settled && block.external.is_none()),
            "a run number never means two runs",
            || format!("run {is:?} of {:?} began again", block.key),
        );
    }
}

/// The answer to a request sent again while its first answer is kept.
pub fn retried(
    again: &Result<Applied, Refusal>,
    first: &Applied,
    op_changed: bool,
    out: &mut Faults,
) {
    // Its creator took back a name in it: it is not the same request now.
    if again == &Err(Refusal::Reused) && op_changed {
        return;
    }
    let same = again.as_ref().is_ok_and(|again| {
        let quiet = &again.transition;
        again.replayed
            && again.reply == first.reply
            && again.operation == first.operation
            && again.effects.is_empty()
            && quiet.deltas.is_empty()
            && quiet.events.is_empty()
            && quiet.receipt.is_none()
    });
    hold(
        out,
        same,
        "a retry gets the first answer and changes nothing",
        || format!("{again:?}, first {first:?}"),
    );
}

/// A report has no receipt. Heard twice, it still counts once.
pub fn reported_twice(before: &View, after: &View, out: &mut Faults) {
    hold(
        out,
        before == after,
        "a report heard twice counts once",
        || format!("before {before:?}\n  after {after:?}"),
    );
}

/// What a new server makes of the runs it finds. What lives elsewhere, such
/// as an agent without a terminal, is neither ended nor lost.
pub fn fates(view: &View, server: InstanceId, fates: &[(BlockKey, RunId, Fate)], out: &mut Faults) {
    for block in view.blocks.values().filter(|block| is_live(block)) {
        let Some(run) = &block.run else {
            continue;
        };
        let fate = fates.iter().find(|(key, _, _)| *key == block.key);
        let fate = fate.map(|(_, id, fate)| (*id, *fate));
        let held = block.home == Home::Here && block.facts.ends_with == EndsWith::Server;
        let want = match (&run.proc, run.state) {
            _ if run.server == server => None,
            _ if !held => Some(Fate::Stays),
            (Some(proc), _) => Some(Fate::Ask(proc.known)),
            (None, RunState::Lost) => Some(Fate::Stays),
            (None, RunState::Starting) => Some(Fate::Lost),
            (None, _) => Some(Fate::Ended),
        };
        hold(
            out,
            fate == want.map(|want| (run.id, want)),
            "a restart neither forgets nor ends what lives elsewhere",
            || format!("{fate:?}, not {want:?}, for {block:?}"),
        );
    }
}
