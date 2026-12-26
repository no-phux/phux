//! An edit changes only what it names: every other record is as it was, to
//! the last field nobody here understands.

use std::collections::BTreeSet;

use phux_core::block::{
    ActsFor, Attribution, Block, BlockKey, Detached, Home, Kept, Op, Open, Party, PlaceAt, Session,
    StartNow, Tab, TabKey, Why, Withdrawn,
};
use phux_core::{SessionKey, SessionLifetime};

use super::tree::Tree;
use super::view::{View, drawn_with};
use super::{Case, Faults, hold, undoing};

const ONLY: &str = "an edit changes only what it names";
const KEPT: &str = "closing blocks never ends a kept session";

pub fn check(case: &Case<'_>, out: &mut Faults) {
    let new = case.made();
    let gone = case.gone();
    let may_go = may_go(case);
    hold(
        out,
        gone.is_subset(&may_go),
        "nothing else is closed",
        || format!("{gone:?} went, of {may_go:?}"),
    );
    hold(out, new.len() <= asked_for(case.op), ONLY, || {
        format!("{new:?} appeared")
    });
    let mut moved: BTreeSet<_> = gone.union(&new).copied().collect();
    moved.extend(placed(case));
    if matches!(case.op, Op::SessionArrange { .. }) {
        // Which tabs it makes and drops is the request itself.
        rows(case, &moved, out);
        return;
    }
    let undone = case
        .undone
        .map_or_else(BTreeSet::new, |undone| undone.tabs());
    let tabs = case.after.tabs.keys();
    let made = tabs.filter(|key| !case.before.tabs.contains_key(key) && !undone.contains(key));
    let (made, may) = (made.count(), tabs_asked_for(case));
    hold(
        out,
        made == may,
        "a request makes the tabs it asks for",
        || format!("{made} instead of {may}"),
    );
    rows(case, &moved, out);
}

fn rows(case: &Case<'_>, moved: &BTreeSet<BlockKey>, out: &mut Faults) {
    for was in case.before.tabs.values() {
        match case.after.tabs.get(&was.key) {
            Some(is) => tab(case, was, is, moved, out),
            None => tab_gone(case, was, moved, out),
        }
    }
    for was in case.before.blocks.values() {
        if let Some(is) = case.after.blocks.get(&was.key) {
            block(case, was, is, out);
        }
    }
    order(case, out);
    for was in case.before.sessions.values() {
        match case.after.sessions.get(&was.key) {
            Some(is) => session(case, was, is, out),
            None => session_gone(case, was, out),
        }
    }
}

/// Whether the request lays out this tab anew; judged where it says how.
fn arranged(case: &Case<'_>, tab: &Tab) -> bool {
    matches!(case.op, Op::SessionArrange { session, .. } if *session == tab.session)
}

fn tab_gone(case: &Case<'_>, was: &Tab, moved: &BTreeSet<BlockKey>, out: &mut Faults) {
    let undone = case
        .undone
        .is_some_and(|undone| undone.tabs().contains(&was.key));
    let emptied = case.before.inside(was.key).is_subset(moved);
    let arranged = arranged(case, was);
    hold(out, undone || emptied || arranged, ONLY, || {
        format!("{was:?} went, though not all in it did")
    });
}

/// An old layout is also the only place its unmatched blocks exist.
fn may_go(case: &Case<'_>) -> BTreeSet<BlockKey> {
    let mut all = may_go_if_closed(case);
    if let Op::SessionArrange {
        session, remote, ..
    } = case.op
    {
        let ours = case.before.blocks.values().filter(|block| {
            block.session == *session && matches!(block.home, Home::Unmatched { .. })
        });
        let listed = |key| remote.iter().any(|entry| entry.key == key);
        all.extend(ours.map(|block| block.key).filter(|key| !listed(*key)));
    }
    all
}

fn may_go_if_closed(case: &Case<'_>) -> BTreeSet<BlockKey> {
    if let Some(target) = case.landing() {
        return case.before.taken_by(target);
    }
    match case.op {
        Op::RunEnded { block, .. } | Op::Withdraw { block, .. } => {
            case.before.with_bound([*block].into())
        }
        Op::Place {
            at: PlaceAt::InsteadOf { block },
            ..
        }
        | Op::Open {
            at: PlaceAt::InsteadOf { block },
            ..
        } => [*block].into(),
        _ => BTreeSet::new(),
    }
}

fn asked_for(op: &Op) -> usize {
    let within = |tab: &phux_core::block::NewTab| -> usize {
        let stacks = tab.layout.leaves().into_iter();
        stacks.map(|stack| stack.blocks.len()).sum()
    };
    match op {
        Op::Open { .. } => 1,
        Op::TabOpen { tab, .. } => within(tab),
        Op::SessionCreate { tabs, .. } | Op::SessionEnsure { tabs, .. } => {
            tabs.iter().map(within).sum()
        }
        // Entries it knows and this host does not.
        Op::SessionArrange { remote, .. } => remote.len(),
        _ => 0,
    }
}

fn tabs_asked_for(case: &Case<'_>) -> usize {
    match case.op {
        Op::TabOpen { .. } => 1,
        Op::SessionCreate { tabs, .. } => tabs.len(),
        Op::SessionEnsure { tabs, .. } if !case.made().is_empty() => tabs.len(),
        _ => usize::from(matches!(case.placing(), Some((_, PlaceAt::NewTab { .. })))),
    }
}

/// The blocks a request says to put somewhere.
fn placed(case: &Case<'_>) -> Vec<BlockKey> {
    match case.op {
        Op::Place { block, .. } => vec![*block],
        Op::Swap { a, b } => vec![*a, *b],
        // What the new layout leaves out, or takes in again.
        Op::SessionArrange { .. } => {
            let blocks = case.before.blocks.keys().copied();
            let placed = |view: &View, key| view.spots.contains_key(&key);
            blocks
                .filter(|key| placed(case.before, *key) != placed(case.after, *key))
                .collect()
        }
        _ => Vec::new(),
    }
}

fn tab(case: &Case<'_>, was: &Tab, is: &Tab, moved: &BTreeSet<BlockKey>, out: &mut Faults) {
    if was == is {
        return;
    }
    let mut want = was.clone();
    let names = |key: &TabKey| *key == was.key;
    match case.op {
        Op::TabRename { tab, name } if names(tab) => want.name.clone_from(name),
        Op::TabLock { tab, locked } if names(tab) => want.locked = *locked,
        Op::TabMove { tab, to, .. } if names(tab) => want.session = *to,
        _ => {}
    }
    let undone = case
        .undone
        .filter(|undone| undone.tabs().contains(&was.key));
    if let Some(undone) = undone {
        // It was there before and after, or it would not be here now.
        let (then, left) = (&undone.before.tabs, &undone.after.tabs);
        if let (Some(then), Some(left)) = (then.get(&was.key), left.get(&was.key)) {
            undoing::give_tab(then, left, &mut want);
        }
    } else if arranged(case, was) {
        want.name.clone_from(&is.name);
        want.layout = is.layout.clone();
    } else if was.layout != is.layout {
        layout(case, was, is, moved, out);
        want.layout = is.layout.clone();
    }
    want.revision = was.revision;
    if want != *was {
        want.revision = was.revision.next();
    }
    hold(out, want == *is, ONLY, || {
        format!("tab was {was:?}\n  is {is:?}\n  not {want:?}")
    });
}

/// Without the blocks that came or went, the layout is the same: every
/// divider, front and unknown field.
fn layout(case: &Case<'_>, was: &Tab, is: &Tab, moved: &BTreeSet<BlockKey>, out: &mut Faults) {
    let (mut want, now) = (Tree::of(was), Tree::of(is));
    let same = match case.op {
        Op::SetDivider {
            between: (a, b),
            share,
        } => {
            let there = want.holds(*a) && want.holds(*b);
            there && want.divide(*a, *b, u64::from(share.get())) && want == now
        }
        Op::SetFront { block } => {
            want.each_spot(&mut |blocks, front| {
                if let Some(at) = blocks.iter().position(|key| key == block) {
                    *front = at;
                }
            });
            want == now
        }
        Op::Swap { a, b } => {
            let other = |key| match key {
                key if key == *a => *b,
                key if key == *b => *a,
                key => key,
            };
            want.renamed(&other) == now
        }
        _ => want.bare(moved) == now.bare(moved),
    };
    hold(out, same, ONLY, || {
        format!("layout was {was:?}\n  is {is:?}")
    });
}

fn block(case: &Case<'_>, was: &Block, is: &Block, out: &mut Faults) {
    if was == is {
        return;
    }
    let mut want = was.clone();
    named(case, &mut want, is);
    if is.session != want.session && follows(case, is) {
        want.session = is.session;
    }
    let host = drawn_with(was);
    let left = host.is_some_and(|host| {
        let host = case.after.blocks.get(&host);
        host.is_none_or(|host| host.session != is.session)
    });
    if left && want.detached == was.detached {
        let why = Why::NotPlaced.into();
        let since = case.now;
        want.detached = Some(Detached { why, since }.into());
    }
    if want != *was {
        want.revision = was.revision.next();
    }
    hold(out, want == *is, ONLY, || {
        format!("block was {was:?}\n  is {is:?}\n  not {want:?}")
    });
}

/// Change in `want` what the request names. What it only decides the server
/// works out, so that is taken from `is` and judged elsewhere.
fn named(case: &Case<'_>, want: &mut Block, is: &Block) {
    let key = is.key;
    let by = case.ask.caller.creator.as_ref();
    let speaks = want.home == Home::Here && by.is_some_and(|by| by.name == want.made_by.creator);
    match case.op {
        Op::Withdraw {
            block,
            why: Withdrawn::NotShared,
        } => {
            // Its name is taken back wherever it was remembered.
            for who in [Some(&mut want.started_by), works_for(&mut want.acts_for)] {
                let who = who.filter(|who| names_block(who, *block));
                if let Some(who) = who {
                    who.label = None;
                }
            }
        }
        // An old client may point its entry at something else.
        Op::SessionArrange { remote, .. } if remote.iter().any(|entry| entry.key == key) => {
            want.home = is.home.clone();
            want.detached.clone_from(&is.detached);
        }
        Op::BlockRename { block, name, .. } if *block == key => {
            // Its creator only suggests; what someone chose stays.
            if !(speaks && want.chosen.name) {
                want.name.clone_from(name);
                want.chosen.known.name = !speaks;
            }
        }
        Op::SetReach { block, reach } if *block == key => {
            if !(speaks && want.chosen.reach) {
                want.reach = *reach;
                want.chosen.known.reach = !speaks;
            }
        }
        Op::SetFacts { block, facts } if *block == key => want.facts = (*facts).into(),
        Op::SetActsFor { block, .. } if *block == key => want.acts_for = is.acts_for.clone(),
        Op::Rebind {
            block,
            bound_to,
            runs_in,
        } if *block == key => {
            want.bound_to = *bound_to;
            want.runs_in = *runs_in;
            // Drawn where it was tied before, it is drawn where it is now.
            if is.detached.is_some() && drawn_with(want).is_some() {
                want.detached.clone_from(&is.detached);
            }
        }
        Op::RunStarted { block, .. }
        | Op::RunResumed { block, .. }
        | Op::RunEnded { block, .. }
        | Op::RunLost { block, .. }
        | Op::StopRun { block, .. }
        | Op::StartAgain { block, .. }
        | Op::HandOver { block, .. }
        | Op::RunAgain { block, .. }
            if *block == key =>
        {
            want.run.clone_from(&is.run);
        }
        Op::Place { .. } | Op::Swap { .. } | Op::SessionArrange { .. }
            if placed(case).contains(&key) =>
        {
            want.detached.clone_from(&is.detached);
            want.session = is.session;
        }
        Op::Open { block, .. } if block.start == StartNow::AlreadyRunning => {
            if case.found().is_some_and(|found| found.key == key) {
                if !want.chosen.name && want.needs.is_empty() {
                    want.name.clone_from(&block.name);
                }
                if !want.chosen.reach && want.needs.is_empty() {
                    want.reach = block.reach;
                }
                if want.needs.is_empty() {
                    want.acts_for = is.acts_for.clone();
                }
                want.run.clone_from(&is.run);
            }
        }
        Op::Undo { .. } => {
            let undone = case.undone.filter(|undone| undone.blocks().contains(&key));
            if let Some(undone) = undone {
                let (then, left) = (&undone.before.blocks[&key], &undone.after.blocks[&key]);
                undoing::give(then, left, want);
            }
        }
        _ => {}
    }
}

const fn works_for(acts_for: &mut Open<ActsFor>) -> Option<&mut Kept<Attribution>> {
    match acts_for {
        Open::Known(ActsFor::One(who)) => Some(who),
        _ => None,
    }
}

pub fn names_block(who: &Attribution, key: BlockKey) -> bool {
    matches!(&who.party, Open::Known(Party::Block(block)) if block.block == key)
}

/// Everything tied to `all`: bound to one, or drawn in the spot of one, or
/// with `up` what one is bound to.
fn tied(view: &View, mut all: BTreeSet<BlockKey>, up: bool) -> BTreeSet<BlockKey> {
    loop {
        let more = view.blocks.values().filter(|block| {
            let within = |key: Option<BlockKey>| key.is_some_and(|key| all.contains(&key));
            let mut above = all.iter().filter_map(|key| view.blocks.get(key));
            within(block.bound_to)
                || within(drawn_with(block))
                || (up && above.any(|other| other.bound_to == Some(block.key)))
        });
        let before = all.len();
        let more: Vec<_> = more.map(|block| block.key).collect();
        all.extend(more);
        if all.len() == before {
            return all;
        }
    }
}

/// Whether a block changed session only because it belongs to one that did.
fn follows(case: &Case<'_>, is: &Block) -> bool {
    let (movers, up) = match case.op {
        Op::TabMove { tab, .. } => (case.before.inside(*tab), true),
        Op::Rebind { block, .. } => ([*block].into(), false),
        _ => (placed(case).into_iter().collect(), false),
    };
    let there = |key: &BlockKey| case.at(*key).session == is.session;
    let movers = movers.into_iter().filter(there).collect();
    tied(case.before, movers, up).contains(&is.key)
}

/// A move takes one session out of the list and puts it where it was asked.
fn order(case: &Case<'_>, out: &mut Faults) {
    let Op::SessionMove { session, before } = case.op else {
        return;
    };
    let listed = |view: &View| {
        let mut all: Vec<_> = view.sessions.values().map(Session::standing).collect();
        all.sort_unstable();
        all.into_iter().map(|(_, key)| key).collect::<Vec<_>>()
    };
    let mut want = listed(case.before);
    if *before != Some(*session) {
        want.retain(|key| key != session);
        let at = want.iter().position(|key| Some(*key) == *before);
        want.insert(at.unwrap_or(want.len()), *session);
    }
    let is = listed(case.after);
    hold(out, is == want, "a session stands where it was put", || {
        format!("{is:?} instead of {want:?}")
    });
}

fn session(case: &Case<'_>, was: &Session, is: &Session, out: &mut Faults) {
    let mut want = was.clone();
    let names = |key: &SessionKey| *key == was.key;
    match case.op {
        Op::SessionRename { session, name } if names(session) => want.name.clone_from(name),
        Op::SessionSetLifetime { session, lifetime } if names(session) => {
            want.lifetime = *lifetime;
        }
        Op::SessionSetProject { session, project } if names(session) => {
            want.attrs.project_link.clone_from(project);
        }
        Op::SessionAccept { session, .. } if names(session) => want.awaiting = false,
        // Those behind may make room; `order` says where all of them stand.
        Op::SessionMove { .. } => want.place = is.place,
        _ => {}
    }
    let undone = case.undone;
    let undone = undone.filter(|undone| undone.sessions().contains(&was.key));
    if let Some(undone) = undone {
        let (then, left) = (&undone.before.sessions, &undone.after.sessions);
        if let Some(left) = left.get(&was.key) {
            undoing::give_session(&then[&was.key], left, &mut want);
        }
    } else if !matches!(case.op, Op::SessionArrange { session, .. } if names(session)) {
        // Tabs come and go; the rest stay in their order.
        let elsewhere = |view: &View, key: &TabKey| view.tabs.get(key).map(|tab| tab.session);
        let moved = |key: &TabKey| matches!(case.op, Op::TabMove { tab, .. } if tab == key);
        let stays = |key: &&TabKey| {
            let own = Some(was.key);
            !moved(key) && elsewhere(case.before, key) == own && elsewhere(case.after, key) == own
        };
        let same = was
            .tabs
            .iter()
            .filter(stays)
            .eq(is.tabs.iter().filter(stays));
        hold(out, same, ONLY, || {
            format!("order was {:?}, is {:?}", was.tabs, is.tabs)
        });
    }
    want.tabs.clone_from(&is.tabs);
    if want != *was {
        want.revision = was.revision.next();
    }
    want.view = is.view;
    hold(out, want == *is, ONLY, || {
        format!("session was {was:?}\n  is {is:?}\n  not {want:?}")
    });
}

fn session_gone(case: &Case<'_>, was: &Session, out: &mut Faults) {
    use phux_core::block::CloseTarget::Session as Whole;
    let closed = case.landing() == Some(Whole(was.key));
    let ephemeral = was.lifetime == SessionLifetime::Ephemeral
        || matches!(
            case.op,
            Op::SessionSetLifetime { session, lifetime: SessionLifetime::Ephemeral }
                if *session == was.key
        )
        || case.undone.is_some_and(|undone| {
            let before = undone.before.sessions.get(&was.key);
            before.is_some_and(|row| row.lifetime == SessionLifetime::Ephemeral)
        });
    let left = case.after.is_empty(was.key);
    hold(out, closed || (ephemeral && left), KEPT, || {
        format!("{was:?} went")
    });
}
