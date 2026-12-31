//! What goes with every change: new records say what was asked, counters
//! rise, a creator's ids stay, and a row this build does not fully
//! understand is left alone.

use phux_core::block::{
    ActsFor, Alias, Block, BlockKey, Chosen, Event, Home, NewBlock, NewTab, Op, Open, Party,
    PlaceAt, Reach, Record, Role, RunState, StartNow, Withdrawn,
};
use phux_core::{SessionKey, Verb};

use super::edits::names_block;
use super::view::View;
use super::{Case, Faults, hold};

pub fn check(case: &Case<'_>, out: &mut Faults) {
    as_asked(case, out);
    views(case, out);
    ids(case, out);
    demands(case, out);
    rights(case, out);
    let events = case.applied.map(|applied| &applied.transition.events);
    let told = |event| events.is_some_and(|events| events.contains(&event));
    let sessions = case.before.sessions.keys();
    let mut gone = sessions.filter(|key| !case.after.sessions.contains_key(key));
    let new = case.made();
    hold(
        out,
        new.iter().all(|key| told(Event::Opened(*key)))
            && gone.all(|key| told(Event::SessionGone(*key))),
        "what happened is told",
        || format!("{events:?}"),
    );
}

fn asked(op: &Op) -> Vec<&NewBlock> {
    if let Op::Open { block, .. } = op {
        return vec![block];
    }
    new_tabs(op).iter().flat_map(blocks_of).collect()
}

pub fn new_tabs(op: &Op) -> &[NewTab] {
    match op {
        Op::TabOpen { tab, .. } => std::slice::from_ref(tab),
        Op::SessionCreate { tabs, .. } | Op::SessionEnsure { tabs, .. } => tabs,
        _ => &[],
    }
}

pub fn blocks_of(tab: &NewTab) -> impl Iterator<Item = &NewBlock> {
    let stacks = tab.layout.leaves().into_iter();
    stacks.flat_map(|stack| &stack.blocks)
}

/// New blocks are what was asked for, and each has a number of its own.
fn as_asked(case: &Case<'_>, out: &mut Faults) {
    let new = case.made();
    let next = case.before.next_alias.0 + u32::try_from(new.len()).unwrap();
    hold(
        out,
        case.after.next_alias == Alias(next),
        "a number is never given out twice",
        || format!("{:?} after {new:?}", case.after.next_alias),
    );
    if new.is_empty() {
        return;
    }
    let opened = case.applied.map_or(&[][..], |a| &a.reply.blocks);
    for ((block, filled), opened) in asked(case.op).iter().zip(&case.ask.filled).zip(opened) {
        let is = case.at(opened.block);
        let state = is.run.as_ref().map(|run| run.state);
        let start = match block.start {
            _ if block.borrow => None,
            StartNow::Later => None,
            StartNow::Yes => Some(RunState::Starting),
            StartNow::AlreadyRunning => Some(RunState::Running),
        };
        let on = match case.op {
            Op::Open { on, .. } => on.map_or(Home::Here, Home::On),
            _ => Home::Here,
        };
        // A creator only suggests a name; whoever opens a block chooses one.
        let decided = block.start != StartNow::AlreadyRunning;
        // What a person chose before it left still counts.
        let name = block.external.clone();
        let name = name.map(|id| (block.made_by.creator.clone(), id));
        let before = name.filter(|_| on == Home::Here);
        let before = before.and_then(|name| case.before.externals.get(&name)?.reach);
        let private = block.reach == Reach::OwnerOnly;
        // Who opens it again may keep it to fewer. Its creator only suggests.
        let keeps = !private || !decided;
        let reach = before.filter(|_| keeps).unwrap_or(block.reach);
        let same = is.alias == opened.alias
            && block.key.is_none_or(|key| key == is.key)
            && is.made_by.known == block.made_by
            && is.chosen.known
                == (Chosen {
                    name: decided && block.name.is_some(),
                    reach: before.is_some() || (decided && private),
                })
            && is.facts.known == filled.facts
            && is.started_by.known == filled.started_by
            && is.name == block.name
            && is.on_end == block.on_end
            && is.bound_to == block.bound_to
            && is.runs_in == block.runs_in
            && is.reach == reach
            && is.external == block.external
            && is.borrowed == block.borrow
            && is.home == on
            && is.created == case.now
            && state == start;
        hold(out, same, "a new block is what was asked for", || {
            format!("{block:?} {filled:?} became {is:?}")
        });
        works_for(case, block, is, out);
    }
}

/// Nobody but a creator says that a block works for a stranger.
fn works_for(case: &Case<'_>, new: &NewBlock, is: &Block, out: &mut Faults) {
    let caller = &case.ask.caller;
    if caller.creator.is_some() || caller.actor == phux_core::Actor::system() {
        return;
    }
    let Open::Known(ActsFor::One(who)) = &is.acts_for else {
        // Or it is a block that is back, and would work for itself.
        let mut others = case.before.blocks.values();
        let back = new.acts_for.is_none()
            && others.any(|other| {
                let who = other.acts_for.known();
                matches!(who, Some(ActsFor::One(who)) if names_block(who, is.key))
            });
        let said = new.acts_for == Some(Role::Unknown) || back;
        hold(out, said, "whose work it does is known", || {
            format!("{is:?}")
        });
        return;
    };
    let own = caller.attribution().party;
    let lead = caller
        .block
        .and_then(|me| case.before.blocks.get(&me.block));
    let behind = match lead.map(|lead| &lead.acts_for) {
        Some(Open::Known(ActsFor::One(behind))) => Some(behind.party.clone()),
        _ => None,
    };
    let stands_for = caller.actor.on_behalf_of.clone();
    let stands_for = stands_for.map(|who| Open::Known(Party::Principal(who.into())));
    let started = match who.party {
        Open::Known(Party::Block(helper)) => {
            // It may be one made by this very request.
            let helper = case.after.blocks.get(&helper.block);
            helper.is_some_and(|helper| helper.started_by.party == own)
        }
        _ => false,
    };
    let party = Some(&who.party);
    let fine =
        party == Some(&own) || party == behind.as_ref() || party == stands_for.as_ref() || started;
    hold(
        out,
        fine,
        "a caller names only itself, whom it works for, or its own blocks",
        || format!("{who:?} by {caller:?}"),
    );
}

/// Everything a reader of a session sees, but for the counter itself.
fn seen(view: &View, key: SessionKey) -> impl PartialEq + use<'_> {
    let session = view.sessions.get(&key).map(|row| {
        let mut row = row.clone();
        row.view = 0;
        row
    });
    let tabs: Vec<_> = view.tabs.values().filter(|t| t.session == key).collect();
    let blocks: Vec<_> = view.blocks.values().filter(|b| b.session == key).collect();
    let closes = view.closes.values();
    let closes: Vec<_> = closes
        .filter(|close| view.session_of(close.target) == Some(key))
        .collect();
    (session, tabs, blocks, closes)
}

fn views(case: &Case<'_>, out: &mut Faults) {
    for (key, was) in &case.before.sessions {
        let Some(is) = case.after.sessions.get(key) else {
            continue;
        };
        let same = seen(case.before, *key) == seen(case.after, *key);
        let fine = if same {
            is.view == was.view
        } else {
            is.view > was.view
        };
        hold(
            out,
            fine,
            "a session's view rises when a reader would see a change",
            || format!("same {same}: {was:?} then {is:?}"),
        );
    }
}

/// A creator's own id means the same block, as long as anyone can ask.
fn ids(case: &Case<'_>, out: &mut Faults) {
    let gone = case.gone();
    for (name, was) in &case.before.externals {
        let Some(is) = case.after.externals.get(name) else {
            hold(
                out,
                super::ids::forgettable(case, was),
                super::ids::FORGOTTEN,
                || format!("{was:?} is forgotten by {:?} at {:?}", case.op, case.now),
            );
            continue;
        };
        let left = case.before.blocks.get(&was.block);
        let left = left.filter(|block| gone.contains(&block.key));
        let last = left.and_then(|block| block.run.as_ref()).map(|run| run.id);
        let back = case.made().contains(&was.block);
        let mut want = was.clone();
        want.last_run = last.max(was.last_run);
        // It goes on from what readers last saw, and never back.
        want.last_revision = is.last_revision;
        let seen = left.map(|block| block.revision).max(was.last_revision);
        hold(
            out,
            is.last_revision >= seen,
            "a revision never means two states",
            || format!("{is:?} after {seen:?}"),
        );
        let now = case.after.blocks.get(&was.block).filter(|_| back);
        hold(
            out,
            now.is_none_or(|now| Some(now.revision) > was.last_revision),
            "a revision never means two states",
            || format!("{now:?} came back after {was:?}"),
        );
        if let Some(left) = left {
            want.left = Some(case.now);
            want.reach = left.chosen.reach.then_some(left.reach);
        }
        if back {
            (want.left, want.unshared) = (None, false);
        }
        if let Op::Withdraw {
            block,
            why: Withdrawn::NotShared,
        } = case.op
        {
            want.unshared |= *block == was.block;
        }
        if left.is_some() || back {
            // Judged with the close, or by the block that is back.
            want.closed = is.closed;
        }
        hold(
            out,
            want == *is,
            "a creator's own id keeps its block and its last run",
            || format!("{was:?} became {is:?}, not {want:?}"),
        );
        let closes = case.landing().is_some();
        hold(
            out,
            is.closed.is_none() || is.closed == was.closed || closes,
            "only a person's close marks an id closed",
            || format!("{is:?} by {:?}", case.op),
        );
        let announced = matches!(
            case.op,
            Op::Open { block, .. } if block.start == StartNow::AlreadyRunning
        );
        hold(
            out,
            !(back && announced && was.closed.is_some()),
            "what someone closed stays closed, what only went along may return",
            || format!("{was:?} is back by its creator's word"),
        );
    }
}

/// A row marked with a need this build does not know may be shown and
/// closed. Ends and closes may change it, and what it follows; nobody may
/// edit it.
fn demands(case: &Case<'_>, out: &mut Faults) {
    const LEFT: &str = "a row that needs a newer build is not edited";
    let block = |key: &BlockKey| {
        let row = case.before.blocks.get(key);
        let is = case.after.blocks.get(key);
        // What runs in it is a fact, not an edit.
        let edited = |row: &Block| {
            is.is_none_or(|is| {
                let (run, revision) = (is.run.clone(), is.revision);
                let same = Block {
                    run,
                    revision,
                    ..row.clone()
                };
                same != *is
            })
        };
        row.is_some_and(|row| !row.needs.is_empty() && edited(row))
    };
    let edited = match case.op {
        Op::Place { block: key, .. }
        | Op::BlockRename { block: key, .. }
        | Op::BlockTag { block: key, .. }
        | Op::BlockNotices { block: key, .. }
        | Op::SetReach { block: key, .. }
        | Op::SetActsFor { block: key, .. }
        | Op::Rebind { block: key, .. }
        | Op::SetFacts { block: key, .. }
        | Op::RunAgain { block: key, .. } => block(key),
        Op::Swap { a, b } => block(a) || block(b),
        Op::Open { .. } => case.found().is_some_and(|found| block(&found.key)),
        Op::Undo { .. } => {
            let undone = case.undone.map(|undone| undone.blocks());
            undone.unwrap_or_default().iter().any(block)
        }
        _ => false,
    };
    hold(out, !edited, LEFT, || format!("block by {:?}", case.op));
    if case.landing().is_some() || matches!(case.op, Op::RunEnded { .. } | Op::Withdraw { .. }) {
        return;
    }
    for was in case
        .before
        .tabs
        .values()
        .filter(|tab| !tab.needs.is_empty())
    {
        // With its last block it goes; short of that nothing changes it.
        let is = case.after.tabs.get(&was.key);
        hold(out, is.is_none_or(|is| is == was), LEFT, || {
            format!("{was:?} became {is:?}")
        });
    }
}

/// A right the caller does not have is asked for by name.
fn rights(case: &Case<'_>, out: &mut Faults) {
    let Some((verb, on)) = &case.ask.barred else {
        return;
    };
    let named: Vec<(Verb, Record)> = match case.op {
        Op::Place { block, .. }
        | Op::BlockRename { block, .. }
        | Op::BlockTag { block, .. }
        | Op::BlockNotices { block, .. }
        | Op::SetReach { block, .. } => {
            vec![(Verb::Organize, Record::Block(*block))]
        }
        Op::Swap { a, b } => [a, b]
            .map(|key| (Verb::Organize, Record::Block(*key)))
            .into(),
        Op::TabRename { tab, .. } | Op::TabLock { tab, .. } | Op::TabMove { tab, .. } => {
            vec![(Verb::Organize, Record::Tab(*tab))]
        }
        Op::SessionRename { session, .. }
        | Op::SessionSetLifetime { session, .. }
        | Op::SessionSetProject { session, .. }
        | Op::SessionNotices { session, .. }
        | Op::SessionAccept { session, .. } => {
            vec![(Verb::Organize, Record::Session(*session))]
        }
        Op::Open {
            at: PlaceAt::Detached { session, .. } | PlaceAt::NewTab { session, .. },
            ..
        } if case.found().is_none() => vec![(Verb::Create, Record::Session(*session))],
        Op::TabOpen { session, .. } => vec![(Verb::Create, Record::Session(*session))],
        Op::StopRun { block, .. } => vec![(Verb::Terminate, Record::Block(*block))],
        _ => Vec::new(),
    };
    let barred = named.iter().any(|(v, r)| (v, r) == (verb, on));
    hold(
        out,
        !barred,
        "a caller needs the right to what it names",
        || format!("{verb:?} {on:?} was refused, and {:?} done", case.op),
    );
}
