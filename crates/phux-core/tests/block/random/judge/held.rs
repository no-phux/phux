//! A run belongs to the registration that has it. Another one of the same
//! creator takes it only when it is lost or its holder is gone.

use phux_core::block::{BlockKey, CreatorGeneration, Home, Op, Run, RunState, StartNow};

use super::{Case, Faults, hold};

const HOLDS: &str = "a run is not taken from a registration that is still here";

/// The run a request speaks about, and the registration it says has it.
fn claim<'a>(case: &'a Case<'_>) -> Option<(BlockKey, &'a Run, Option<CreatorGeneration>)> {
    let by = case.ask.caller.creator.as_ref().map(|by| by.generation);
    let (key, named, claimed) = match case.op {
        Op::RunStarted {
            block,
            run,
            generation,
            ..
        }
        | Op::RunResumed {
            block,
            run,
            generation,
            ..
        }
        | Op::StartAgain {
            block,
            run,
            generation,
        } => (*block, Some(*run), Some(*generation)),
        Op::RunEnded { block, run, .. }
        | Op::RunLost { block, run }
        | Op::RunSaved { block, run, .. } => (*block, Some(*run), by),
        Op::Withdraw { block, .. } => (*block, None, by),
        Op::Open { block, .. } if block.start == StartNow::AlreadyRunning => {
            let found = case.before.externals.iter().find(|((creator, id), _)| {
                *creator == block.made_by.creator && Some(id) == block.external.as_ref()
            });
            // For the server it goes to the newest.
            let live = case.creators.get(&block.made_by.creator);
            let newest = live.and_then(|live| live.last().copied());
            (found?.1.block, None, by.or(newest))
        }
        _ => return None,
    };
    // One that must stop may belong to a block that is gone, or was reborn.
    let stops = case.before.stops.values();
    let mut stops = stops.filter(|stop| stop.block == key);
    let waits = stops.find(|stop| named.is_none_or(|run| stop.run.id == run));
    let block = case.before.blocks.get(&key);
    let block = block.filter(|block| block.home == Home::Here);
    let own = block.and_then(|block| block.run.as_ref());
    let run = match named {
        Some(_) => waits.map(|stop| &stop.run).or(own),
        // Withdrawing also takes back what waits to stop.
        None if matches!(case.op, Op::Withdraw { .. }) => own.or_else(|| waits.map(|s| &s.run)),
        None => own,
    }?;
    Some((key, run, claimed))
}

/// Whether someone else, still here, has the run a request speaks about.
fn holder(case: &Case<'_>) -> Option<(BlockKey, CreatorGeneration)> {
    let (key, run, claimed) = claim(case)?;
    let block = case
        .before
        .blocks
        .get(&key)
        .map(|block| &block.made_by.creator);
    let mut stops = case.before.stops.values();
    let creator = block.or_else(|| {
        let stop = stops.find(|stop| stop.block == key);
        stop.map(|stop| &stop.creator)
    });
    let live = creator.and_then(|creator| case.creators.get(creator));
    let here = live.is_some_and(|live| live.contains(&run.generation));
    let going = run.state.may_be_running() && run.state != RunState::Lost;
    // The server reports for any of them, naming none.
    let other = claimed.is_some_and(|claimed| claimed != run.generation);
    (here && going && other).then_some((key, run.generation))
}

pub fn check(case: &Case<'_>, out: &mut Faults) {
    let holder = holder(case);
    hold(out, holder.is_none(), HOLDS, || {
        format!("{holder:?} still had it when {:?} was done", case.op)
    });
}

/// Whether a refusal names the one that really has it.
pub fn is_true(case: &Case<'_>, block: BlockKey, generation: CreatorGeneration) -> bool {
    holder(case) == Some((block, generation))
}
