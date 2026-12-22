//! What is true of the records at any moment, whatever happened.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::block::{ActsFor, Block, BlockKey, CloseTarget, Home, Open, Party, RunState};

use super::super::upheaval::MOST_BOUND;
use super::view::{View, drawn_with};
use super::{Faults, hold};

pub fn check(view: &View, out: &mut Faults) {
    places(view, out);
    order(view, out);
    for block in view.blocks.values() {
        ties(view, block, out);
        run(block, out);
        names(view, block, out);
    }
    leftovers(view, out);
}

const ONE_PLACE: &str = "a block is in exactly one place";

fn places(view: &View, out: &mut Faults) {
    let mut spots: BTreeMap<BlockKey, u32> = BTreeMap::new();
    for tab in view.tabs.values() {
        for stack in tab.layout.leaves() {
            for block in stack.blocks() {
                *spots.entry(*block).or_default() += 1;
                let session = view.blocks.get(block).map(|block| block.session);
                hold(
                    out,
                    session == Some(tab.session),
                    "a tab holds only blocks of its session",
                    || format!("{block:?} of {session:?} in {tab:?}"),
                );
            }
        }
    }
    for block in view.blocks.values() {
        let spots = spots.get(&block.key).copied().unwrap_or(0);
        let detached = u32::from(block.detached.is_some());
        hold(out, spots + detached == 1, ONE_PLACE, || {
            format!("{spots} spots for {block:?}")
        });
        hold(
            out,
            spots == 0 || block.facts.placeable,
            "a block with nothing to show is in no tab",
            || format!("{block:?}"),
        );
    }
}

fn order(view: &View, out: &mut Faults) {
    let mut ordered = BTreeSet::new();
    for session in view.sessions.values() {
        for key in &session.tabs {
            let own = view.tabs.get(key).is_some_and(|t| t.session == session.key);
            hold(
                out,
                own && ordered.insert(*key),
                "a tab is once in the order of its session",
                || format!("{key:?} in {session:?}"),
            );
        }
        let ended = view.is_ephemeral(session.key) && view.is_empty(session.key);
        hold(
            out,
            !ended,
            "a session that ends when empty is not empty",
            || format!("{session:?}"),
        );
    }
    let all: BTreeSet<_> = view.tabs.keys().copied().collect();
    hold(out, ordered == all, "every tab is in a session", || {
        format!("ordered {ordered:?}, stored {all:?}")
    });
    let intake = view.sessions.contains_key(&view.intake);
    hold(
        out,
        intake && !view.is_ephemeral(view.intake),
        "the intake session stays",
        || format!("{:?}", view.sessions),
    );
    let names: BTreeSet<_> = view.sessions.values().map(|s| s.name.as_str()).collect();
    hold(
        out,
        names.len() == view.sessions.len(),
        "a session's name is its own",
        || format!("{names:?}"),
    );
}

/// Whether following `next` from `key` ever comes back to it.
fn returns(key: BlockKey, next: impl Fn(BlockKey) -> Option<BlockKey>) -> bool {
    let mut seen = BTreeSet::new();
    let mut at = next(key);
    while let Some(now) = at.filter(|now| seen.insert(*now)) {
        if now == key {
            return true;
        }
        at = next(now);
    }
    false
}

fn ties(view: &View, block: &Block, out: &mut Faults) {
    if let Some(parent) = block.bound_to {
        let parent = view.blocks.get(&parent);
        hold(
            out,
            parent.is_some_and(|parent| {
                parent.session == block.session
                    && parent.home == block.home
                    && parent.facts.can_be_bound_to
            }),
            "a bound block is with the one it is bound to",
            || format!("{block:?} bound to {parent:?}"),
        );
    }
    hold(
        out,
        block.bound_to.is_some() || !block.facts.needs_binding,
        "what exists only bound is bound",
        || format!("{block:?}"),
    );
    if let Some(shows) = drawn_with(block) {
        let there = view.blocks.get(&shows);
        hold(
            out,
            there.is_some_and(|there| there.session == block.session),
            "a block is drawn in one that is there",
            || format!("{block:?} drawn in {there:?}"),
        );
    }
    let row = view.parents(block.key).len();
    hold(
        out,
        row <= MOST_BOUND,
        "no more than 64 blocks are bound in a row",
        || format!("{row} up from {block:?}"),
    );
    let of = |key: BlockKey| view.blocks.get(&key);
    let bound = returns(block.key, |key| of(key)?.bound_to);
    let drawn = returns(block.key, |key| drawn_with(of(key)?));
    let works = returns(block.key, |key| works_for(view, of(key)?));
    hold(
        out,
        !(bound || drawn || works),
        "nothing is bound to, drawn in or works for itself",
        || format!("bound {bound}, drawn {drawn}, works {works}: {block:?}"),
    );
}

/// The block here that `block` works for.
fn works_for(view: &View, block: &Block) -> Option<BlockKey> {
    let Open::Known(ActsFor::One(who)) = &block.acts_for else {
        return None;
    };
    let Open::Known(Party::Block(other)) = who.known.party else {
        return None;
    };
    let home = match view.blocks.get(&other.block)?.home {
        Home::Here => view.host,
        Home::On(host) => host,
        Home::Unmatched { .. } => return None,
    };
    (home == other.host).then_some(other.block)
}

fn run(block: &Block, out: &mut Faults) {
    let Some(run) = &block.run else {
        return;
    };
    let over = matches!(run.state, RunState::Ended | RunState::Failed);
    hold(
        out,
        run.ended.is_some() == over && run.outcome.is_some() == over && run.id.get() > 0,
        "a run has an end and an outcome exactly when it is over",
        || format!("{block:?}"),
    );
}

fn names(view: &View, block: &Block, out: &mut Faults) {
    let same = view.blocks.values().filter(|b| b.alias == block.alias);
    hold(
        out,
        same.count() == 1 && block.alias < view.next_alias,
        "a number means one block",
        || format!("{block:?}, next {:?}", view.next_alias),
    );
    hold(
        out,
        !(block.borrowed && block.home == Home::Here) && block.home != Home::On(view.host),
        "a block runs here or elsewhere, not both",
        || format!("{block:?}"),
    );
    let Some(id) = &block.external else {
        return;
    };
    if block.home != Home::Here {
        return;
    }
    let row = view
        .externals
        .get(&(block.made_by.creator.clone(), id.clone()));
    hold(
        out,
        row.is_some_and(|row| row.block == block.key && row.closed.is_none()),
        "a creator's own id names one block",
        || format!("{row:?} for {block:?}"),
    );
}

fn leftovers(view: &View, out: &mut Faults) {
    for close in view.closes.values() {
        let intake = close.target == CloseTarget::Session(view.intake);
        hold(
            out,
            view.has(close.target) && !intake,
            "a close waits only for something that is there",
            || format!("{close:?}"),
        );
    }
    for stop in view.stops.values() {
        let block = view.blocks.get(&stop.block);
        let run = block.and_then(|block| block.run.as_ref());
        let still = run.is_some_and(|run| run.id == stop.run.id);
        hold(
            out,
            !still && stop.run.state.may_be_running(),
            "a stop waits only for a run that goes on without its block",
            || format!("{stop:?}"),
        );
    }
    for owed in view.owed.values() {
        let still = view.blocks.get(&owed.block);
        let still = still.is_some_and(|block| block.home == Home::On(owed.host));
        hold(
            out,
            !still && owed.host != view.host,
            "a close is owed only for what has left",
            || format!("{owed:?}"),
        );
    }
}
