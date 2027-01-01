//! A close is all or nothing, respects locks, ends nothing that was only
//! started by what it closes, and nothing that already lived elsewhere.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::OperationId;
use phux_core::Verb;
use phux_core::block::{
    BlockKey, CloseTarget, Effect, EndsWith, Event, Gone, Home, HostKey, Op, PendingClose, Record,
    RunState, StartNow, StopBy, Withdrawn,
};

use super::edits::names_block;
use super::view::{View, is_guest, is_live};
use super::{Case, Faults, hold};

const WHOLE: &str = "a close is all or nothing";

pub fn check(case: &Case<'_>, out: &mut Faults) {
    locks(case, out);
    joins(case, out);
    closes(case, out);
    if let Some(target) = case.landing() {
        landed(case, target, out);
    }
    if let Op::Close {
        target,
        only_if_empty,
        ..
    } = case.op
    {
        allowed(case, *target, out);
        let taken = case.before.taken_by(*target);
        let ends = |key: &&BlockKey| {
            let block = &case.before.blocks[*key];
            // What another host never said about its own block may be going.
            let live = block
                .run
                .as_ref()
                .map_or(block.borrowed, |_| is_live(block));
            live && !unshown(case.before, *target, **key)
        };
        let running = taken.iter().find(ends);
        hold(
            out,
            running.is_none() || !only_if_empty,
            "closing only what has stopped closes nothing that runs",
            || format!("{running:?} of {target:?}"),
        );
    }
    stops(case, out);
    waiting(case, out);
    debts(case, out);
}

/// Whether closing `target` only takes a block off this host's screens.
fn unshown(view: &View, target: CloseTarget, key: BlockKey) -> bool {
    is_guest(&view.blocks[&key]) && target != CloseTarget::Block(key)
}

fn allowed(case: &Case<'_>, target: CloseTarget, out: &mut Faults) {
    let Some((no, on)) = &case.ask.barred else {
        return;
    };
    let bars = |key: &BlockKey| {
        let verb = if unshown(case.before, target, *key) {
            Verb::Organize
        } else {
            Verb::Terminate
        };
        *no == verb && *on == Record::Block(*key)
    };
    let barred = case.before.taken_by(target).iter().any(bars);
    hold(out, !barred, "a close needs the right to all of it", || {
        format!("{no:?} {on:?} was refused, and {target:?} closed")
    });
}

fn locks(case: &Case<'_>, out: &mut Faults) {
    let whole = matches!(
        case.op,
        Op::Close {
            target: CloseTarget::Session(_),
            ..
        }
    );
    // Things that already happened, and closes judged when they were asked.
    let report = matches!(
        case.op,
        Op::RunEnded { .. }
            | Op::RunLost { .. }
            | Op::RunStarted { .. }
            | Op::RunResumed { .. }
            | Op::StartAgain { .. }
            | Op::HandOver { .. }
            | Op::Withdraw { .. }
            | Op::CloseExpired { .. }
    );
    for tab in case.before.tabs.values().filter(|tab| tab.locked) {
        if whole || report {
            break;
        }
        let there = case.after.tabs.contains_key(&tab.key);
        let kept = there && !case.after.staying(tab.key).is_empty();
        let empty_before = case.before.staying(tab.key).is_empty();
        hold(
            out,
            kept || (there && empty_before),
            "no close or move empties a locked tab",
            || format!("{tab:?}"),
        );
    }
    // One whose last program is stopping by itself may be locked: it still
    // ends by itself.
    let closing = case.after.closing();
    let closed = |tab| !case.after.inside(tab).is_disjoint(&closing);
    for tab in case.after.tabs.values().filter(|tab| tab.locked) {
        let was = case.before.tabs.get(&tab.key);
        let now = was.is_none_or(|was| !was.locked);
        hold(
            out,
            !now || !case.after.staying(tab.key).is_empty() || !closed(tab.key),
            "a lock is not put on a tab that a close already empties",
            || format!("{tab:?}, closes {:?}", case.after.closes),
        );
    }
}

/// An old timer never takes what came after it was set.
fn joins(case: &Case<'_>, out: &mut Faults) {
    for (key, close) in &case.after.closes {
        if !case.before.closes.contains_key(key) {
            continue;
        }
        let was = case.before.taken_by(close.target);
        let is = case.after.taken_by(close.target);
        let more: Vec<_> = is.difference(&was).collect();
        hold(
            out,
            more.is_empty(),
            "nothing new joins what is closing",
            || format!("{more:?} joined {close:?}"),
        );
    }
}

/// Which pending closes came, changed and went, and why.
fn closes(case: &Case<'_>, out: &mut Faults) {
    const RECORD: &str = "a close waits until it lands, is undone, or has nothing left";
    for (key, was) in &case.before.closes {
        let harder = matches!(
            case.op,
            Op::Close { target, force: true, undo_for_ms: 1.., .. } if *target == was.target
        );
        let kept = |is: &PendingClose| {
            let mut want = was.clone();
            want.force |= harder;
            if let Op::Withdraw {
                block,
                why: Withdrawn::NotShared,
            } = case.op
                && names_block(&want.by, *block)
            {
                want.by.label = None;
            }
            *is == want
        };
        let is = case.after.closes.get(key);
        let fine = is.map_or_else(|| may_vanish(case, *key, was), kept);
        hold(out, fine, RECORD, || {
            format!("{was:?} became {:?}", case.after.closes.get(key))
        });
    }
    let new = case.after.closes.iter();
    let new: BTreeMap<_, _> = new
        .filter(|(key, _)| !case.before.closes.contains_key(key))
        .collect();
    let (
        Op::Close {
            target,
            undo_for_ms: undo @ 1..,
            force,
            ..
        },
        None,
    ) = (case.op, case.landing())
    else {
        hold(out, new.is_empty(), RECORD, || format!("{new:?} appeared"));
        return;
    };
    let mut same = case
        .after
        .closes
        .values()
        .filter(|row| row.target == *target);
    let row = same.next();
    let again = case.before.closes.values().any(|row| row.target == *target);
    let fine = row.is_some_and(|row| {
        let asked = row.close == case.operation
            && row.asked == case.now
            && row.until.0 == case.now.0 + u64::from(*undo)
            && row.force == *force
            && row.by.known == case.ask.caller.attribution();
        let told = case.applied.and_then(|applied| applied.reply.closing);
        let told = told.is_some_and(|told| (told.close, told.until) == (row.close, row.until));
        told && (again || asked)
    });
    hold(
        out,
        fine && new.len() == usize::from(!again),
        RECORD,
        || format!("{:?} left {row:?}", case.op),
    );
}

fn may_vanish(case: &Case<'_>, key: OperationId, was: &PendingClose) -> bool {
    let named = match case.op {
        Op::UndoClose { close: Some(close) } | Op::CloseExpired { close } => *close == key,
        Op::UndoClose { close: None } => {
            let asked = |row: &PendingClose| (row.asked, row.close);
            let newest = case.before.closes.values().map(asked).max();
            // A caller with less than every right may reach an older one.
            case.ask.barred.is_some() || newest == Some(asked(was))
        }
        // Someone wants it after all, or what it is bound to.
        Op::Place { block, .. } => {
            let mut parents = case.before.parents(*block).into_iter();
            parents.any(|parent| was.target == CloseTarget::Block(parent))
        }
        _ => false,
    };
    named || case.landing() == Some(was.target) || !case.after.has(was.target)
}

fn landed(case: &Case<'_>, target: CloseTarget, out: &mut Faults) {
    let taken = case.before.taken_by(target);
    let gone = case.gone();
    hold(out, gone == taken, WHOLE, || {
        format!("{target:?} covers {taken:?} and took {gone:?}")
    });
    hold(out, !case.after.has(target), WHOLE, || {
        format!("{target:?} is still there")
    });
    if let Op::CloseExpired { close } = case.op {
        let until = case.before.closes[close].until;
        hold(
            out,
            until <= case.now,
            "a close can be undone until its time is up",
            || format!("until {until:?}, landed {:?}", case.now),
        );
    }
    for key in &gone {
        let block = &case.before.blocks[key];
        let why = if unshown(case.before, target, *key) {
            Gone::Unshown
        } else {
            Gone::Closed
        };
        let events = case.applied.map(|applied| &applied.transition.events);
        let told = events.is_some_and(|events| events.contains(&Event::Left(*key, why)));
        hold(out, told, "what left is told, and why", || {
            format!("{key:?} {why:?}: {events:?}")
        });
        let Some(id) = block.external.clone() else {
            continue;
        };
        if block.home != Home::Here {
            continue;
        }
        let named = target == CloseTarget::Block(*key) || block.bound_to.is_none();
        let row = &case.after.externals[&(block.made_by.creator.clone(), id)];
        hold(
            out,
            row.closed == named.then_some(case.now),
            "what someone closed stays closed, what only went along may return",
            || format!("{row:?}"),
        );
    }
}

/// Whether someone asked before to have a block's run killed at once.
fn forced(case: &Case<'_>, key: BlockKey) -> bool {
    let run = case.before.blocks.get(&key).and_then(|b| b.run.as_ref());
    run.is_some_and(|run| run.stop == Some(StopBy::Force.into()))
}

/// Whether a run still has to stop once someone says that they have it.
fn stopping(case: &Case<'_>, key: BlockKey) -> bool {
    let run = case.after.blocks.get(&key).and_then(|b| b.run.as_ref());
    run.is_some_and(|run| run.state == RunState::Stopping)
}

/// Which programs are told to stop: those a close or an end takes with it,
/// each once, and no other.
fn stops(case: &Case<'_>, out: &mut Faults) {
    let gone = case.gone();
    let mut want: Vec<(BlockKey, bool)> = Vec::new();
    let runs = |key: &BlockKey| {
        let block = &case.before.blocks[key];
        is_live(block) && !matches!(block.home, Home::Unmatched { .. })
    };
    if let Some(target) = case.landing() {
        let force = match case.op {
            Op::Close { force, .. } => *force,
            Op::CloseExpired { close } => case.before.closes[close].force,
            _ => false,
        };
        let here = |key: &&BlockKey| {
            let elsewhere = matches!(case.before.blocks[*key].home, Home::On(_));
            !elsewhere && !unshown(case.before, target, **key) && runs(key)
        };
        let here = gone.iter().filter(here);
        want.extend(here.map(|key| (*key, force || forced(case, *key))));
    }
    match case.op {
        Op::RunEnded { block, .. } | Op::Withdraw { block, .. } => {
            // One on another host is told there.
            let here = |key: &&BlockKey| case.before.blocks[*key].home == Home::Here;
            let others = gone.iter().filter(here);
            let others = others.filter(|key| *key != block && runs(key));
            want.extend(others.map(|key| (*key, forced(case, *key))));
        }
        Op::StopRun { block, force, .. } if runs(block) => {
            want.push((*block, *force || forced(case, *block)));
        }
        // Whoever has it now may never have heard that it must stop.
        Op::RunStarted { block, run, .. }
        | Op::RunResumed { block, run, .. }
        | Op::HandOver { block, run, .. } => {
            let stop = case.before.stops.get(&(*block, *run));
            want.extend(stop.map(|stop| (*block, stop.force)));
            let has = !matches!(case.op, Op::RunStarted { .. });
            if stop.is_none() && has && stopping(case, *block) {
                want.push((*block, forced(case, *block)));
            }
        }
        // Nobody else can stop a process of the server's own.
        Op::RunLost { block, run } if !case.before.stops.contains_key(&(*block, *run)) => {
            let own = &case.before.blocks[block];
            let asked = own.run.as_ref();
            let asked = asked.is_some_and(|run| run.stop.is_some() && run.proc.is_some());
            if asked && own.facts.ends_with == EndsWith::Server {
                want.push((*block, forced(case, *block)));
            }
        }
        Op::Open { block, .. } if block.start == StartNow::AlreadyRunning => {
            let found = case.found().map(|found| found.key);
            let found = found.filter(|key| stopping(case, *key));
            want.extend(found.map(|key| (key, forced(case, key))));
        }
        _ => {}
    }
    let effects = case.applied.map_or(&[][..], |applied| &applied.effects);
    let mut told: Vec<_> = effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Stop {
                block, run, force, ..
            } => {
                let was = case.before.blocks.get(&block.block);
                let held = was.and_then(|was| was.run.as_ref());
                let held = held.is_some_and(|was| was.id == *run)
                    || case.before.stops.contains_key(&(block.block, *run));
                hold(
                    out,
                    held,
                    "the run that is stopped is the one there",
                    || format!("{effect:?} for {was:?}"),
                );
                Some((block.block, *force))
            }
            _ => None,
        })
        .collect();
    told.sort_unstable();
    want.sort_unstable();
    hold(
        out,
        told == want,
        "a close stops what it closes and nothing else",
        || format!("told {told:?}, not {want:?}"),
    );
}

/// A program whose block is gone is remembered until someone says it is over.
fn waiting(case: &Case<'_>, out: &mut Faults) {
    const KEPT: &str = "a program is never left running with nothing to remember it";
    let mut want: BTreeSet<_> = case.before.stops.keys().copied().collect();
    let force = match case.op {
        Op::Close { force, .. } => *force,
        Op::CloseExpired { close } => case.before.closes[close].force,
        _ => false,
    };
    let asked = match case.op {
        Op::CloseExpired { close } => *close,
        _ => case.operation,
    };
    for key in case.gone() {
        let block = &case.before.blocks[&key];
        // It said itself that it is over, or only that it is not shared now.
        let named = matches!(
            case.op,
            Op::RunEnded { block, .. } | Op::Withdraw { block, .. } if *block == key
        );
        if block.home != Home::Here || !is_live(block) || named {
            continue;
        }
        let Some(run) = &block.run else {
            continue;
        };
        want.insert((key, run.id));
        let row = case.after.stops.get(&(key, run.id));
        let whole = row.is_some_and(|row| {
            row.run == *run
                && row.creator == block.made_by.creator
                && row.ends_with == block.facts.ends_with
                && (row.force, row.close, row.since)
                    == (force || forced(case, key), asked, case.now)
        });
        hold(out, whole, KEPT, || format!("{block:?} left {row:?}"));
    }
    match case.op {
        Op::RunEnded { block, run, .. } => {
            want.remove(&(*block, *run));
        }
        // Nobody holds it and nobody knows its process.
        Op::RunLost { block, run } => {
            let stop = case.before.stops.get(&(*block, *run));
            if stop.is_some_and(|stop| stop.run.proc.is_none()) {
                want.remove(&(*block, *run));
            }
        }
        Op::Withdraw { block, .. } => want.retain(|(key, _)| key != block),
        _ => {}
    }
    let is: BTreeSet<_> = case.after.stops.keys().copied().collect();
    hold(out, is == want, KEPT, || format!("{is:?}, not {want:?}"));
    for (key, was) in &case.before.stops {
        let about = matches!(
            case.op,
            Op::RunStarted { block, run, .. }
            | Op::RunResumed { block, run, .. }
            | Op::HandOver { block, run, .. }
                if (*block, *run) == *key
        );
        let is = case.after.stops.get(key);
        let mut same = was.clone();
        if let Some(is) = is.filter(|_| about) {
            // Who has it now, and what process it is.
            same.run.generation = is.run.generation;
            // Only its creator says that it is still going.
            if !matches!(case.op, Op::HandOver { .. }) {
                same.run.server = case.server;
                same.run.state = RunState::Stopping;
            }
            same.run.proc.clone_from(&is.run.proc);
        }
        hold(
            out,
            is.is_none_or(|is| *is == same),
            "an edit changes only what it names",
            || format!("{was:?} became {is:?}"),
        );
    }
}

/// What another host must be told: closed blocks that run there, unless they
/// lived there before and only their tab or session closed.
fn debts(case: &Case<'_>, out: &mut Faults) {
    let mut want: BTreeSet<(HostKey, BlockKey)> = case.before.owed.keys().copied().collect();
    let mut tell = BTreeSet::new();
    if let Some(target) = case.landing() {
        for key in case.gone() {
            if let Home::On(host) = case.before.blocks[&key].home
                && !unshown(case.before, target, key)
            {
                tell.insert((host, key));
            }
        }
    }
    // What is bound to a block that ends goes with it, there too.
    if let Op::RunEnded { block, .. } | Op::Withdraw { block, .. } = case.op {
        for key in case.gone().into_iter().filter(|key| key != block) {
            let row = &case.before.blocks[&key];
            if let Home::On(host) = row.home
                && !row.borrowed
            {
                tell.insert((host, key));
            }
        }
    }
    want.extend(&tell);
    if let Op::OwedSettled { host, block, close } = case.op {
        // Only the close it answers: a later one is still owed.
        let owed = case.before.owed.get(&(*host, *block));
        if owed.is_some_and(|owed| owed.close == *close) {
            want.remove(&(*host, *block));
        }
    }
    let owed: BTreeSet<_> = case.after.owed.keys().copied().collect();
    let effects = case.applied.map_or(&[][..], |applied| &applied.effects);
    let told: BTreeSet<_> = effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Tell {
                host,
                block,
                close,
                force,
            } => {
                let owed = case.after.owed.get(&(*host, *block));
                let same = owed.is_some_and(|owed| (owed.close, owed.force) == (*close, *force));
                same.then_some((*host, *block))
            }
            _ => None,
        })
        .collect();
    hold(
        out,
        owed == want && told == tell,
        "another host is told of a close exactly when it has something to end",
        || format!("owed {owed:?}, not {want:?}; told {told:?}, not {tell:?}"),
    );
    let same = case.before.owed.iter().all(|(key, row)| {
        let is = case.after.owed.get(key);
        is.is_none_or(|is| is == row)
    });
    hold(out, same, "an edit changes only what it names", || {
        format!("owed {:?}", case.after.owed)
    });
}
