//! Runs: what each word about one does to it, and who may say it.

use std::collections::BTreeSet;

use phux_core::block::{
    Block, BlockKey, Delta, Effect, EndsWith, Event, Home, Kept, OnEnd, Op, Outcome, Run, RunId,
    RunState, StartNow, StopBy, Withdrawn,
};

use super::view::is_live;
use super::{Case, Faults, hold};

const OWN: &str = "only its own creator speaks for a block";
const SAYS: &str = "a run is what was last said about it";

pub fn check(case: &Case<'_>, out: &mut Faults) {
    speaker(case, out);
    left_run(case, out);
    told_ended(case, out);
    kept_past(case, out);
    starts(case, out);
    let key = match case.op {
        Op::RunStarted { block, .. }
        | Op::RunResumed { block, .. }
        | Op::RunEnded { block, .. }
        | Op::RunLost { block, .. }
        | Op::RunSaved { block, .. }
        | Op::StopRun { block, .. }
        | Op::StartAgain { block, .. }
        | Op::HandOver { block, .. }
        | Op::RunAgain { block, .. } => *block,
        _ => return,
    };
    // About a run whose block is gone: judged with what waits to stop.
    let Some(block) = case.before.blocks.get(&key) else {
        return;
    };
    if matches!(
        case.op,
        Op::RunStarted { run, .. }
            | Op::RunResumed { run, .. }
            | Op::HandOver { run, .. }
            | Op::RunEnded { run, .. }
            | Op::RunLost { run, .. } if case.before.stops.contains_key(&(key, *run))
    ) {
        return;
    }
    let was = block.run.as_ref();
    let is = case.after.blocks.get(&key).and_then(|b| b.run.as_ref());
    if let Op::RunEnded { outcome, .. } = case.op {
        ended(case, key, outcome, was, is, out);
        return;
    }
    let fine = is.is_some_and(|is| said(case, was, is));
    hold(out, fine, SAYS, || {
        format!("{:?}: {was:?} became {is:?}", case.op)
    });
}

/// The state of a run someone says they have: one that was asked to stop is
/// stopping, also if it was lost in between.
fn stops(was: &Run) -> RunState {
    if was.state == RunState::Stopping || was.stop.is_some() {
        RunState::Stopping
    } else {
        RunState::Running
    }
}

/// Whether a run that did not end is what the request says.
fn said(case: &Case<'_>, was: Option<&Kept<Run>>, is: &Kept<Run>) -> bool {
    let live = was.filter(|was| was.state.may_be_running());
    let same = live.filter(|was| was.id == is.id);
    let whole = same.is_none_or(|was| was.extra == is.extra && was.started == is.started);
    let asked = match case.op {
        Op::StopRun { force, .. } => {
            let by = if *force {
                StopBy::Force
            } else {
                StopBy::Asking
            };
            Some(by)
        }
        _ => None,
    };
    let before = same.and_then(|was| was.stop.as_ref()?.known().copied());
    let stop = before.max(asked).map(Into::into);
    let whole = whole && is.stop == stop;
    // Another host may be further on than the run it was asked for.
    let elsewhere = |was: &Kept<Run>| {
        let home = case.op_block().map(|block| &block.home);
        was.state == RunState::Starting && home != Some(&Home::Here)
    };
    let over = live.is_none_or(elsewhere);
    let next = over && was.is_none_or(|was| was.id < is.id);
    whole
        && match case.op {
            Op::RunStarted {
                run,
                generation,
                proc,
                ..
            } => {
                let state = same.map_or(RunState::Running, |was| stops(was));
                // Said again, it adds the process and takes nothing back.
                let again = same.filter(|was| was.state != RunState::Starting);
                let lost = same.is_some_and(|was| was.state == RunState::Lost);
                let proc_was = same.and_then(|was| was.proc.as_deref());
                (same.is_some() || next)
                    && !lost
                    && again.is_none_or(|was| was.generation == *generation)
                    && (is.id, is.generation, is.state) == (*run, *generation, state)
                    && is.server == case.server
                    && is.proc.as_deref() == proc_was.or(proc.as_ref())
            }
            Op::RunResumed {
                run, generation, ..
            } => same.is_some_and(|was| {
                (is.id, is.generation, is.state) == (*run, *generation, stops(was))
                    && is.server == case.server
            }),
            // The same run in the same state, with someone newer who is here.
            Op::HandOver {
                run, generation, ..
            } => same.is_some_and(|was| {
                let maker = case.op_block().map(|block| &block.made_by.creator);
                let live = maker.and_then(|maker| case.creators.get(maker));
                was.state != RunState::Starting
                    && was.generation < *generation
                    && live.is_some_and(|live| live.contains(generation))
                    && (is.id, is.generation, is.state) == (*run, *generation, was.state)
                    // Nobody has looked whether it is still there.
                    && is.server == was.server
                    && is.proc == was.proc
            }),
            // The same run, asked of someone newer who is here.
            Op::StartAgain {
                run, generation, ..
            } => same.is_some_and(|was| {
                let ends = case.op_block().map(|block| block.facts.ends_with);
                let maker = case.op_block().map(|block| &block.made_by.creator);
                let live = maker.and_then(|maker| case.creators.get(maker));
                was.state == RunState::Starting
                    && ends != Some(EndsWith::Server)
                    && was.generation < *generation
                    && live.is_some_and(|live| live.contains(generation))
                    && (is.id, is.generation, is.state) == (*run, *generation, RunState::Starting)
                    && is.server == case.server
            }),
            Op::RunLost { run, .. } => {
                same.is_some_and(|was| was.id == *run) && is.state == RunState::Lost
            }
            Op::StopRun { run, .. } => same.is_some_and(|was| {
                let lost = was.state == RunState::Lost;
                let state = if lost {
                    RunState::Lost
                } else {
                    RunState::Stopping
                };
                is.id == *run && is.state == state
            }),
            Op::RunAgain { .. } => {
                next && is.state == RunState::Starting && is.server == case.server
            }
            Op::RunSaved { run, .. } => was == Some(is) && is.id == *run,
            _ => true,
        }
}

fn ended(
    case: &Case<'_>,
    key: BlockKey,
    outcome: &Outcome,
    was: Option<&Kept<Run>>,
    is: Option<&Kept<Run>>,
    out: &mut Faults,
) {
    let block = &case.before.blocks[&key];
    let stays = match outcome {
        Outcome::NotStarted { .. } => true,
        Outcome::Unobserved => block.facts.placeable || block.facts.can_run_again,
        _ => false,
    };
    let goes = !stays && block.on_end == OnEnd::Remove;
    let want = if goes {
        case.before.with_bound([key].into())
    } else {
        BTreeSet::new()
    };
    let gone = case.gone();
    hold(
        out,
        gone == want,
        "what ends takes only what is bound to it, and only when it goes",
        || format!("{gone:?} went with {key:?}, not {want:?}"),
    );
    let state = match outcome {
        Outcome::NotStarted { .. } => RunState::Failed,
        _ => RunState::Ended,
    };
    let fine = is.is_none_or(|is| {
        was.is_some_and(|was| was.id == is.id && was.extra == is.extra)
            && is.state == state
            && is.ended == Some(case.now)
            && is.outcome.as_ref().and_then(|outcome| outcome.known()) == Some(outcome)
    });
    let current = was.is_some_and(|was| was.state.may_be_running());
    hold(out, fine && current, SAYS, || {
        format!("{was:?} became {is:?}")
    });
}

/// Only the server, or the block's own creator, says these.
fn speaker(case: &Case<'_>, out: &mut Faults) {
    let caller = &case.ask.caller;
    if caller.actor == phux_core::Actor::system() {
        return;
    }
    let key = match case.op {
        Op::RunStarted { block, .. }
        | Op::RunResumed { block, .. }
        | Op::RunEnded { block, .. }
        | Op::RunLost { block, .. }
        | Op::RunSaved { block, .. }
        | Op::Withdraw { block, .. }
        | Op::SetActsFor { block, .. }
        | Op::Rebind { block, .. } => *block,
        Op::Open { block, .. } if block.start == StartNow::AlreadyRunning => {
            let new = case.placing().map(|(key, _)| key);
            let found = case.found().map(|found| found.key);
            let Some(key) = found.or(new) else {
                return;
            };
            key
        }
        _ => return,
    };
    let Some(by) = caller.creator.as_ref().map(|by| &by.name) else {
        hold(out, false, OWN, || format!("{caller:?} for {key:?}"));
        return;
    };
    let block = case.before.blocks.get(&key);
    let block = block.or_else(|| case.after.blocks.get(&key));
    let own = block.is_some_and(|b| b.made_by.creator == *by && b.home == Home::Here);
    // A block that is gone may still have a run, or an id to come back by.
    let mut stops = case.before.stops.values();
    let mut ids = case.before.externals.values();
    let left = stops.any(|stop| stop.block == key && stop.creator == *by)
        || (block.is_none() && ids.any(|id| id.block == key && id.creator == *by));
    hold(out, own || left, OWN, || format!("{by:?} for {block:?}"));
}

/// A run another replaced is kept, with what a newer build said about it.
fn kept_past(case: &Case<'_>, out: &mut Faults) {
    let deltas = case.applied.map(|applied| &applied.transition.deltas);
    for was in case.before.blocks.values() {
        let is = case.after.blocks.get(&was.key);
        let (Some(old), Some(is)) = (&was.run, is.and_then(|is| is.run.as_ref())) else {
            continue;
        };
        if old.id == is.id {
            continue;
        }
        let old = serde_json::to_value(old).unwrap();
        let same = |delta: &Delta| match delta {
            Delta::PastRun(key, run) if *key == was.key => {
                serde_json::to_value(&**run).unwrap() == old
            }
            _ => false,
        };
        let kept = deltas.is_some_and(|deltas| deltas.iter().any(same));
        hold(out, kept, "unknown data is never lost", || {
            format!("past run {old} left as {deltas:?}")
        });
    }
}

/// Taken back because it ended, a block leaves its last run with how. Taken
/// back for another reason, it leaves none: nobody said that it ended.
fn left_run(case: &Case<'_>, out: &mut Faults) {
    let Op::Withdraw { block, why } = case.op else {
        return;
    };
    let row = case.before.blocks.get(block);
    let mut want = row.and_then(|row| row.run.clone());
    match why {
        Withdrawn::Ended { outcome } => {
            for run in want.iter_mut().filter(|run| run.state.may_be_running()) {
                let known = outcome.known();
                run.state = known.map_or(RunState::Ended, Outcome::ends_in);
                run.ended = Some(case.now);
                run.outcome = Some(outcome.clone());
            }
        }
        _ => want = None,
    }
    let deltas = case.applied.map(|applied| &applied.transition.deltas);
    let left = deltas
        .into_iter()
        .flatten()
        .filter_map(|delta| match delta {
            Delta::PastRun(key, run) if key == block => Some(&**run),
            _ => None,
        });
    let left: Vec<_> = left.collect();
    hold(
        out,
        left == want.iter().collect::<Vec<_>>(),
        "what ended leaves how it ended",
        || format!("{left:?}, not {want:?}"),
    );
}

/// How a run ended is always told, once, also when its block goes with it or
/// was gone already.
fn told_ended(case: &Case<'_>, out: &mut Faults) {
    let (key, run, outcome) = match case.op {
        Op::RunEnded {
            block,
            run,
            outcome,
            ..
        } => (*block, Some(*run), Some(outcome)),
        Op::Withdraw {
            block,
            why: Withdrawn::Ended { outcome },
        } => {
            let own = case.before.blocks.get(block).and_then(|b| b.run.as_ref());
            let own = own.filter(|run| run.state.may_be_running());
            (*block, own.map(|run| run.id), outcome.known())
        }
        _ => return,
    };
    let Some(run) = run else { return };
    let events = case.applied.map(|applied| &applied.transition.events);
    let events = events.into_iter().flatten();
    let told = events.filter(|event| {
        matches!(event, Event::RunChanged { block, run: of, outcome: how, .. }
            if (*block, *of) == (key, run) && how.as_ref().and_then(|how| how.known()) == outcome)
    });
    let told = told.count();
    hold(out, told == 1, "how a run ended is told once", || {
        format!("told {told} times by {:?}", case.op)
    });
    let events = case.applied.map(|applied| &applied.transition.events);
    let events: Vec<_> = events.into_iter().flatten().collect();
    let left = events
        .iter()
        .position(|event| matches!(event, Event::Left(gone, _) if *gone == key));
    let ended = events.iter().position(
        |event| matches!(event, Event::RunChanged { block, run: of, .. } if (*block, *of) == (key, run)),
    );
    hold(
        out,
        left.is_none() || ended < left,
        "how a run ended is told before its block leaves",
        || format!("{events:?}"),
    );
}

/// What starts is what the request asks to start, each once.
fn starts(case: &Case<'_>, out: &mut Faults) {
    let new = case.made();
    let begins = |block: &&Block| {
        let state = block.run.as_ref().map(|run| run.state);
        new.contains(&block.key) && state == Some(RunState::Starting)
    };
    let new = case.after.blocks.values().filter(begins);
    let mut want: Vec<(BlockKey, RunId)> = new.filter_map(run_of).collect();
    if let Op::RunAgain { block, .. } = case.op {
        let was = &case.before.blocks[block];
        hold(out, !is_live(was), "a block runs once at a time", || {
            format!("{was:?}")
        });
        want.extend(case.after.blocks.get(block).and_then(run_of));
    }
    if let Op::StartAgain { block, run, .. } = case.op {
        want.push((*block, *run));
    }
    let effects = case.applied.map_or(&[][..], |applied| &applied.effects);
    let mut told: Vec<_> = effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Start { block, run, .. } => Some((block.block, *run)),
            _ => None,
        })
        .collect();
    told.sort_unstable();
    want.sort_unstable();
    hold(out, told == want, "what was asked to start starts", || {
        format!("told {told:?}, not {want:?}")
    });
}

fn run_of(block: &Block) -> Option<(BlockKey, RunId)> {
    let run = block.run.as_ref()?;
    Some((block.key, run.id))
}
