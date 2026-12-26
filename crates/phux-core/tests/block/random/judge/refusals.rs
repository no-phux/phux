//! A refusal gives a reason that is true, and only a request that asks for
//! something impossible is told it would break a rule.

use std::collections::BTreeSet;

use phux_core::block::{
    Block, BlockKey, Broken, CloseTarget, CreatorName, EndsWith, Home, NewBlock, Op, PlaceAt,
    Record, Refusal, Role, Rule, RunState, Why,
};

use phux_core::SessionKey;

use super::super::upheaval::MOST_BOUND;
use super::follow::{blocks_of, new_tabs};
use super::view::{View, drawn_with, is_live};
use super::{Case, Faults, hold};

pub fn check(case: &Case<'_>, refusal: &Refusal, out: &mut Faults) {
    if let Refusal::Breaks(broken) = refusal {
        hold(
            out,
            asks_for(case, broken),
            "a request that looks valid is not told it breaks a rule",
            || format!("{:?}: {broken}", case.op),
        );
        return;
    }
    hold(
        out,
        is_true(case, refusal),
        "a refusal gives a true reason",
        || format!("{:?}: {refusal:?}", case.op),
    );
    let straight_after = case
        .undone
        .is_some_and(|undone| *undone.after == *case.before);
    let vague = matches!(refusal, Refusal::ChangedSince(_) | Refusal::NotFound(_));
    hold(
        out,
        !(straight_after && vague),
        "what was just done can be undone",
        || format!("{:?}: {refusal:?}", case.op),
    );
}

/// Whether the session named in the refusal has the name that is wanted: the
/// one that has it now, not the one that wants it back.
fn has_the_name(case: &Case<'_>, key: SessionKey) -> bool {
    let name = case.before.sessions.get(&key).map(|row| &row.name);
    match case.op {
        Op::SessionRename { name: new, .. } | Op::SessionCreate { name: new, .. } => {
            name == Some(new)
        }
        Op::Undo { .. } => case.undone.is_some_and(|undone| {
            let mut back = undone.sessions().into_iter();
            back.any(|back| back != key && name == Some(&undone.before.sessions[&back].name))
        }),
        _ => false,
    }
}

/// What another host never said about its own block may be going.
fn may_run(block: &Block) -> bool {
    is_live(block) || (block.borrowed && block.run.is_none())
}

fn there(view: &View, record: &Record) -> bool {
    match record {
        Record::Session(key) => view.sessions.contains_key(key),
        Record::Tab(key) => view.tabs.contains_key(key),
        Record::Block(key) => view.blocks.contains_key(key),
        Record::Close(key) => view.closes.contains_key(key),
        Record::Owed { host, block } => view.owed.contains_key(&(*host, *block)),
        _ => true,
    }
}

fn is_true(case: &Case<'_>, refusal: &Refusal) -> bool {
    let view = case.before;
    let block = |key: &BlockKey| view.blocks.get(key);
    match refusal {
        Refusal::Unauthorized { verb, on, .. } => {
            case.ask.barred.as_ref() == Some(&(*verb, on.clone()))
        }
        Refusal::NotTheOwner => !may_say(case) || super::held::had_later(case),
        Refusal::HeldElsewhere { block, generation } => {
            super::held::is_true(case, *block, *generation)
        }
        Refusal::NotFound(record) => !there(view, record) || another_debt(case),
        Refusal::Conflict { current } => match case.op {
            Op::SessionAccept { session, expected } => {
                view.sessions[session].revision == *current && current != expected
            }
            Op::RunAgain {
                block: key,
                expected,
                ..
            } => view.blocks[key].revision == *current && current != expected,
            _ => false,
        },
        Refusal::Stale { current } => {
            let (Op::RunStarted { block: key, .. }
            | Op::RunResumed { block: key, .. }
            | Op::RunEnded { block: key, .. }
            | Op::RunLost { block: key, .. }
            | Op::RunSaved { block: key, .. }
            | Op::StartAgain { block: key, .. }
            | Op::HandOver { block: key, .. }
            | Op::StopRun { block: key, .. }) = case.op
            else {
                return false;
            };
            block(key).is_some_and(|b| b.run.as_ref().map(|run| run.id) == *current)
        }
        Refusal::Closing(close) => view.closes.get(close).is_some_and(|close| {
            // Placing a block, or half of a bound pair, takes its close back.
            let own = |key: BlockKey| close.target == CloseTarget::Block(key);
            !matches!(case.op, Op::Place { block, .. } if view.parents(*block).into_iter().any(own))
        }),
        Refusal::TabLocked(tab) => {
            let locked = view.tabs.get(tab).is_some_and(|tab| tab.locked);
            // Or it asks for a lock on what a close is about to empty.
            let late = matches!(case.op, Op::TabLock { .. } | Op::Undo { .. });
            (locked && would_empty(case, *tab)) || (late && view.staying(*tab).is_empty())
        }
        Refusal::Intake => match case.op {
            Op::Close { target, .. } => *target == CloseTarget::Session(view.intake),
            Op::SessionSetLifetime { session, .. } => *session == view.intake,
            _ => false,
        },
        Refusal::NameTaken(key) => has_the_name(case, *key),
        Refusal::StillRunning(key) => block(key).is_some_and(may_run),
        // It may have started unseen.
        Refusal::Uncertain(key) if matches!(case.op, Op::StartAgain { .. }) => {
            block(key).is_some_and(|block| block.facts.ends_with == EndsWith::Server)
        }
        Refusal::Uncertain(key) => {
            let run = block(key).and_then(|block| block.run.as_ref());
            run.map_or_else(
                || block(key).is_some_and(|block| block.borrowed),
                |run| run.state == RunState::Lost,
            )
        }
        Refusal::OnlyOnce(key) => block(key).is_some_and(|b| !b.facts.can_run_again),
        Refusal::CreatorAway(name) => is_away(case, name),
        Refusal::ClosedHere { block: key, .. } => block(key).is_none(),
        Refusal::AlreadyHere(key) => twice(case) || block(key).is_some(),
        Refusal::IdTaken(key) => {
            let mut ids = view.externals.values();
            twice(case) || ids.any(|id| id.block == *key)
        }
        Refusal::NothingToLock(tab) => nothing_stays(case, *tab),
        Refusal::CloseOwed(key) => view.owed.keys().any(|(_, owed)| owed == key),
        Refusal::Bound { block: key, .. } => {
            let own = block(key).is_some_and(|b| b.bound_to.is_some() || drawn_with(b).is_some());
            own || view.blocks.values().any(|b| b.bound_to == Some(*key)) || named(case, *key)
        }
        Refusal::NoPlace(key) => !view.spots.contains_key(key),
        Refusal::TooNew { record, .. } => match record {
            Record::Session(key) => !view.sessions[key].needs.is_empty(),
            Record::Tab(key) => !view.tabs[key].needs.is_empty(),
            Record::Block(key) => !view.blocks[key].needs.is_empty(),
            _ => false,
        },
        Refusal::ChangedSince(_) => match case.op {
            Op::SessionArrange { session, seen, .. } => {
                let now = view.sessions[session].tabs.iter();
                let now = now.map(|key| (*key, view.tabs[key].revision));
                !now.eq(seen.iter().copied())
            }
            // Whichever record it names, something is not as it was left.
            _ => case.undone.is_some_and(|undone| *undone.after != *view),
        },
        Refusal::TooEarly(until) => case.now < *until,
        Refusal::Reused | Refusal::Unwritable { .. } | Refusal::NameReserved(_) => false,
        // Nothing to undo, a layout that can't take it, a contradiction: the
        // request alone decides.
        _ => true,
    }
}

fn named(case: &Case<'_>, key: BlockKey) -> bool {
    matches!(case.op, Op::Rebind { block, .. } if *block == key)
}

/// Whether one request opens the same creator's id twice.
const fn twice(case: &Case<'_>) -> bool {
    matches!(
        case.op,
        Op::TabOpen { .. } | Op::SessionCreate { .. } | Op::SessionEnsure { .. }
    )
}

/// Whether a creator is not here, or not as the registration a request names.
fn is_away(case: &Case<'_>, name: &CreatorName) -> bool {
    let live = case.creators.get(name);
    match case.op {
        Op::HandOver { generation, .. } | Op::StartAgain { generation, .. } => {
            live.is_none_or(|live| !live.contains(generation))
        }
        _ => live.is_none_or(BTreeSet::is_empty),
    }
}

/// Whether the caller had every right to say what it said.
fn may_say(case: &Case<'_>) -> bool {
    let caller = &case.ask.caller;
    let server = caller.actor == phux_core::Actor::system();
    // Only the server asks again, and only a newer registration.
    if let Op::StartAgain {
        block,
        run,
        generation,
    }
    | Op::HandOver {
        block,
        run,
        generation,
    } = case.op
    {
        let stop = case.before.stops.get(&(*block, *run));
        let block = case.before.blocks.get(block);
        let own = block.and_then(|block| block.run.as_ref());
        let run = stop.map(|stop| &stop.run).or(own);
        return server && run.is_some_and(|run| run.generation < *generation);
    }
    let (key, generation) = match case.op {
        Op::RunStarted {
            block, generation, ..
        }
        | Op::RunResumed {
            block, generation, ..
        } => (block, Some(*generation)),
        Op::RunEnded { block, .. }
        | Op::RunLost { block, .. }
        | Op::RunSaved { block, .. }
        | Op::Withdraw { block, .. }
        | Op::SetActsFor { block, .. }
        | Op::Rebind { block, .. } => (block, None),
        _ => return server,
    };
    let Some(block) = case.before.blocks.get(key) else {
        return false;
    };
    // A run of its earlier life may still be waiting to stop.
    let named = match case.op {
        Op::RunStarted { run, .. }
        | Op::RunResumed { run, .. }
        | Op::RunEnded { run, .. }
        | Op::RunLost { run, .. } => Some(*run),
        _ => None,
    };
    let stop = named.and_then(|run| case.before.stops.get(&(*key, run)));
    let run = stop.map(|stop| &stop.run).or(block.run.as_ref());
    let held = run.map(|run| run.generation);
    if server {
        return generation.is_none_or(|generation| held <= Some(generation));
    }
    let by = caller.creator.as_ref();
    let own = by.is_some_and(|by| {
        block.home == Home::Here && by.name == block.made_by.creator && super::is_heard(case)
    });
    let reports = matches!(
        case.op,
        Op::RunEnded { .. } | Op::RunLost { .. } | Op::RunSaved { .. } | Op::Withdraw { .. }
    );
    let older = generation.is_some_and(|generation| held > Some(generation));
    own && !older && !(reports && held != by.map(|by| by.generation))
}

/// Nothing stays in the tab. Of a new one that is so when all it was to hold
/// is bound to what is leaving.
fn nothing_stays(case: &Case<'_>, tab: phux_core::block::TabKey) -> bool {
    let view = case.before;
    if view.tabs.contains_key(&tab) {
        return view.staying(tab).is_empty();
    }
    let leaves = |new: &NewBlock| new.bound_to.is_some_and(|to| view.goes(to));
    let mut locked = new_tabs(case.op).iter().filter(|tab| tab.locked);
    locked.any(|tab| blocks_of(tab).all(leaves))
}

fn would_empty(case: &Case<'_>, tab: phux_core::block::TabKey) -> bool {
    let staying = case.before.staying(tab);
    let leaves: BTreeSet<_> = match case.op {
        Op::Close { target, .. } => case.before.taken_by(*target),
        // What it takes the place of goes, and it may be stopping itself.
        Op::Place {
            block,
            at: PlaceAt::InsteadOf { block: old },
        } => [*block, *old].into(),
        Op::Place { block, .. } => [*block].into(),
        Op::StopRun { block, .. } => case.before.taken_by(CloseTarget::Block(*block)),
        _ => return true,
    };
    staying.is_subset(&leaves)
}

/// Another host answered an earlier close than the one it is owed.
fn another_debt(case: &Case<'_>) -> bool {
    let Op::OwedSettled { host, block, close } = case.op else {
        return false;
    };
    let owed = case.before.owed.get(&(*host, *block));
    owed.is_some_and(|owed| owed.close != *close)
}

/// Whether the request itself, read against the records its caller could
/// see, asks for what the rule forbids.
fn asks_for(case: &Case<'_>, broken: &Broken) -> bool {
    let blank = |name: &str| name.trim().is_empty();
    let view = case.before;
    let itself = match case.op {
        Op::Rebind {
            block,
            bound_to,
            runs_in,
        } => {
            let runs_in = runs_in.map(|other| other.block);
            [*bound_to, runs_in].contains(&Some(*block))
        }
        Op::RunStarted { run, .. } => run.get() == 0,
        _ => false,
    };
    if itself {
        return true;
    }
    match &broken.rule {
        Rule::BadName => match case.op {
            Op::SessionCreate { .. } | Op::SessionEnsure { .. } | Op::TabOpen { .. } => true,
            Op::SessionRename { name, .. } => blank(name),
            Op::TabRename { name, .. } | Op::BlockRename { name, .. } => {
                name.as_deref().is_some_and(blank)
            }
            Op::Open { block, .. } => block.name.as_deref().is_some_and(blank),
            _ => false,
        },
        Rule::EphemeralEmpty => {
            matches!(case.op, Op::SessionCreate { .. } | Op::SessionEnsure { .. })
        }
        Rule::NotPlaceable(_) => !matches!(case.op, Op::Undo { .. }),
        Rule::ShownNowhere(_) => drawn_nowhere(case),
        Rule::Unbound => matches!(
            case.op,
            Op::Rebind { bound_to: None, .. }
                | Op::SetFacts { .. }
                | Op::Open { .. }
                | Op::TabOpen { .. }
                | Op::SessionCreate { .. }
                | Op::SessionEnsure { .. }
        ),
        // An ephemeral session left with only what is bound to another's.
        Rule::NoSession(_) => binds_wrong(view, case),
        Rule::BoundToMissing(_) | Rule::BoundToUnfit(_) | Rule::BoundApart(_) | Rule::BoundLoop => {
            binds_wrong(view, case)
        }
        Rule::BoundTooDeep => too_deep(case),
        Rule::ActsForLoop => match case.op {
            Op::SetActsFor { .. }
            | Op::TabOpen { .. }
            | Op::SessionCreate { .. }
            | Op::SessionEnsure { .. } => true,
            Op::Open { block, .. } => matches!(block.acts_for, Some(Role::One(_))),
            _ => false,
        },
        _ => false,
    }
}

/// Whether the request draws something in a block that is not there, is in
/// another session, or is drawn in it in turn.
fn drawn_nowhere(case: &Case<'_>) -> bool {
    let (key, at) = match case.op {
        Op::Place { block, at } => (Some(*block), at),
        Op::Open { at, .. } => (None, at),
        _ => return false,
    };
    let PlaceAt::Detached {
        session,
        why: Why::ShownWith { block },
    } = at
    else {
        return false;
    };
    let mut seen = BTreeSet::new();
    let mut next = Some(*block);
    while let Some(at) = next.filter(|at| seen.insert(*at)) {
        if Some(at) == key {
            return true;
        }
        next = case.before.blocks.get(&at).and_then(drawn_with);
    }
    let shows = case.before.blocks.get(block);
    shows.is_none_or(|shows| shows.session != *session)
}

/// Whether the parent a request names is one the block can't have.
fn binds_wrong(view: &View, case: &Case<'_>) -> bool {
    let unfit = |new: &NewBlock, session, home: &Home| {
        let parent = new.bound_to.map(|key| view.blocks.get(&key));
        parent.is_some_and(|parent| {
            parent.is_none_or(|parent| {
                Some(parent.session) != session
                    || parent.home != *home
                    || !parent.facts.can_be_bound_to
            })
        })
    };
    match case.op {
        Op::Open { block, at, on } => {
            let of = |key: &BlockKey| view.blocks.get(key).map(|block| block.session);
            let session = match at {
                PlaceAt::NewTab { session, .. } | PlaceAt::Detached { session, .. } => {
                    Some(*session)
                }
                PlaceAt::Beside { block, .. }
                | PlaceAt::Stack { with: block }
                | PlaceAt::InsteadOf { block } => of(block),
                PlaceAt::Edge { tab, .. } => view.tabs.get(tab).map(|tab| tab.session),
            };
            unfit(block, session, &on.map_or(Home::Here, Home::On))
        }
        // Blocks made together, or what a creator declares: neither is
        // the caller's to know.
        Op::TabOpen { .. }
        | Op::SessionCreate { .. }
        | Op::SessionEnsure { .. }
        | Op::SetFacts { .. } => true,
        Op::Rebind {
            block,
            bound_to: Some(parent),
            ..
        } => {
            let (child, parent) = (&view.blocks[block], view.blocks.get(parent));
            let under = view.taken_by(CloseTarget::Block(*block));
            parent.is_none_or(|parent| {
                under.contains(&parent.key)
                    || parent.home != child.home
                    || !parent.facts.can_be_bound_to
            })
        }
        _ => false,
    }
}

/// Whether the request binds a block below so many others that the row, with
/// what is bound below it in turn, gets longer than one may be.
fn too_deep(case: &Case<'_>) -> bool {
    let view = case.before;
    let above = |parent: &BlockKey| view.parents(*parent).len();
    match case.op {
        Op::Open { block, .. } => block
            .bound_to
            .as_ref()
            .is_some_and(|p| above(p) >= MOST_BOUND),
        Op::Rebind {
            block,
            bound_to: Some(parent),
            ..
        } => {
            let top = view.parents(*block).len();
            let under = view.taken_by(CloseTarget::Block(*block));
            let below = under.iter().map(|key| view.parents(*key).len() - top + 1);
            above(parent) + below.max().unwrap_or(1) > MOST_BOUND
        }
        // Each of its blocks may be bound to one that is here.
        Op::TabOpen { .. } | Op::SessionCreate { .. } | Op::SessionEnsure { .. } => {
            let mut longest = view.blocks.keys().map(above);
            longest.any(|depth| depth >= MOST_BOUND)
        }
        _ => false,
    }
}
