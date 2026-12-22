//! What was put somewhere is where it was put.

use phux_core::block::{ArrangedTab, BlockKey, NewTab, Op, PlaceAt, Share, Tab, TabKey, Why};
use phux_core::{SessionKey, SessionLifetime};

use super::tree::Tree;
use super::view::drawn_with;
use super::{Case, Faults, hold};

const WHERE: &str = "what is placed is where it was asked for";

pub fn check(case: &Case<'_>, out: &mut Faults) {
    if let Some((key, at)) = case.placing() {
        let there = is_there(case, key, at);
        hold(out, there, WHERE, || {
            format!(
                "{key:?} {at:?}: {:?}, tabs {:?}",
                case.at(key),
                case.after.tabs
            )
        });
        company(case, key, out);
    }
    match case.op {
        Op::TabMove { tab, to, index } => {
            let at = usize::from(*index);
            hold(out, ordered_at(case, *to, *tab, Some(at)), WHERE, || {
                format!("{tab:?} {at}: {:?}", case.after.sessions.get(to))
            });
            for key in case.after.inside(*tab) {
                company(case, key, out);
            }
        }
        Op::SessionArrange { session, tabs, .. } => arranged(case, *session, tabs, out),
        Op::Swap { a, b } => {
            let was = |key| case.before.spots.get(&key);
            let is = |key| case.after.spots.get(&key);
            let swapped = was(*a) == is(*b) && was(*b) == is(*a);
            hold(out, swapped, WHERE, || format!("{a:?} and {b:?}"));
            company(case, *a, out);
            company(case, *b, out);
        }
        Op::TabOpen {
            session,
            index,
            tab,
        } => {
            let index = index.map(usize::from);
            tabs(case, *session, index, std::slice::from_ref(tab), out);
        }
        Op::SessionCreate {
            name,
            lifetime,
            tabs: made,
            ..
        }
        | Op::SessionEnsure {
            name,
            lifetime,
            tabs: made,
            ..
        } => session(case, name, *lifetime, made, out),
        _ => {}
    }
}

/// A whole layout: these tabs in this order, and what it leaves out is in no
/// tab.
fn arranged(case: &Case<'_>, session: SessionKey, asked: &[ArrangedTab], out: &mut Faults) {
    let order = &case.after.sessions[&session].tabs;
    hold(
        out,
        order.iter().eq(asked.iter().map(|tab| &tab.key)),
        WHERE,
        || format!("{order:?} for {asked:?}"),
    );
    for new in asked {
        let is = &case.after.tabs[&new.key];
        let as_asked = Tab {
            layout: new.layout.clone(),
            ..is.clone()
        };
        let same = Tree::of(is).plain() == Tree::of(&as_asked).plain();
        hold(out, same && is.name == new.name, WHERE, || {
            format!("{new:?} became {is:?}")
        });
    }
    for (key, was) in &case.before.spots {
        let ours = case.before.tabs[was].session == session;
        let left_out = ours && !case.after.spots.contains_key(key);
        let detached = case.at(*key).detached.as_deref();
        let why = detached.and_then(|detached| detached.why.known());
        hold(
            out,
            !left_out || why == Some(&Why::NotPlaced),
            WHERE,
            || format!("{:?} was left out", case.at(*key)),
        );
    }
}

/// What is only drawn in a block's spot goes where it goes.
fn company(case: &Case<'_>, key: BlockKey, out: &mut Faults) {
    let drawn = case.before.blocks.values();
    let drawn = drawn.filter(|block| block.bound_to.is_none() && drawn_with(block) == Some(key));
    for block in drawn {
        let is = case.after.blocks.get(&block.key);
        let together = is.is_none_or(|is| is.session == case.at(key).session);
        hold(
            out,
            together,
            "what is drawn in a block goes where it goes",
            || format!("{is:?} stayed behind {:?}", case.at(key)),
        );
    }
}

/// Whether a tab is in a session's order at an index, or as far as there is.
fn ordered_at(case: &Case<'_>, session: SessionKey, tab: TabKey, index: Option<usize>) -> bool {
    let Some(session) = case.after.sessions.get(&session) else {
        return false;
    };
    let last = session.tabs.len().saturating_sub(1);
    let want = index.map_or(last, |index| index.min(last));
    session.tabs.get(want) == Some(&tab)
}

fn is_there(case: &Case<'_>, key: BlockKey, at: &PlaceAt) -> bool {
    let is = case.at(key);
    let tab = case.after.spots.get(&key).map(|tab| &case.after.tabs[tab]);
    let part = |share: &Option<Share>| u64::from(share.unwrap_or(Share::HALF).get());
    // A tab as it was before this block came into it or moved within it.
    let without = |tab: &Tab| {
        let was = case.before.tabs.get(&tab.key)?;
        Tree::of(was).bare(&[key].into())
    };
    match (at, tab) {
        (PlaceAt::Detached { session, why }, None) => {
            let detached = is.detached.as_deref();
            let since = detached.is_some_and(|d| d.since == case.now);
            is.session == *session && since && detached.and_then(|d| d.why.known()) == Some(why)
        }
        (
            PlaceAt::NewTab {
                session,
                index,
                name,
            },
            Some(tab),
        ) => {
            let index = index.map(usize::from);
            tab.session == *session
                && tab.name == *name
                && !tab.locked
                && Tree::of(tab) == Tree::alone(key)
                && ordered_at(case, *session, tab.key, index)
        }
        (PlaceAt::Beside { block, side, share }, Some(tab)) => {
            let beside = without(tab);
            let beside = beside.as_ref().and_then(|tree| tree.spot(*block));
            let now = Tree::of(tab);
            beside.is_some_and(|beside| now.has_beside(key, beside, *side, part(share)))
        }
        (PlaceAt::Stack { with }, Some(tab)) => {
            let tree = Tree::of(tab);
            let Some(Tree::Spot { blocks, front, .. }) = tree.spot(key) else {
                return false;
            };
            let at = |key| blocks.iter().position(|block| *block == key);
            at(key) == at(*with).map(|at| at + 1) && at(key) != Some(*front)
        }
        (
            PlaceAt::Edge {
                tab: named,
                side,
                share,
            },
            Some(tab),
        ) => {
            let now = Tree::of(tab);
            // Alone in it already: there is nothing to be beside.
            let Some(rest) = without(tab) else {
                let was = case.before.tabs.get(&tab.key).map(Tree::of);
                return tab.key == *named && was == Some(now);
            };
            tab.key == *named && now.has_beside(key, &rest, *side, part(share))
        }
        (PlaceAt::InsteadOf { block }, tab) => {
            let Some(old) = case.before.spots.get(block) else {
                let old = case.before.blocks.get(block);
                // Unless it was drawn in the very block that takes its place.
                return tab.is_none()
                    && old.is_some_and(|old| {
                        let why = is.detached.as_ref().and_then(|d| d.why.known());
                        let itself = drawn_with(old) == Some(key);
                        old.detached == is.detached || (itself && why == Some(&Why::NotPlaced))
                    });
            };
            let took = |name| if name == *block { key } else { name };
            tab.is_some_and(|tab| {
                let rest = without(tab);
                tab.key == *old && rest.is_some_and(|rest| rest.renamed(&took) == Tree::of(tab))
            })
        }
        _ => false,
    }
}

fn tabs(
    case: &Case<'_>,
    session: SessionKey,
    index: Option<usize>,
    asked: &[NewTab],
    out: &mut Faults,
) {
    let Some(applied) = case.applied else {
        return;
    };
    let mut opened = applied.reply.blocks.iter().map(|opened| opened.block);
    for (nth, new) in asked.iter().enumerate() {
        let tab = applied.reply.tabs.get(nth);
        let tab = tab.and_then(|key| case.after.tabs.get(key));
        let at = index.or(Some(nth));
        let same = tab.is_some_and(|tab| {
            let (want, now) = (new.layout.leaves(), tab.layout.leaves());
            let stacks = want.len() == now.len()
                && want.iter().zip(now).all(|(want, now)| {
                    let blocks: Vec<_> = opened.by_ref().take(want.blocks.len()).collect();
                    now.blocks() == blocks && now.default_front() == blocks[usize::from(want.front)]
                });
            stacks
                && tab.name == new.name
                && tab.locked == new.locked
                && (tab.session == session)
                && (case.before.sessions.contains_key(&session) && index.is_none()
                    || ordered_at(case, session, tab.key, at))
        });
        hold(out, same, WHERE, || format!("{new:?} became {tab:?}"));
    }
}

fn session(
    case: &Case<'_>,
    name: &str,
    lifetime: SessionLifetime,
    asked: &[NewTab],
    out: &mut Faults,
) {
    let Some(applied) = case.applied else {
        return;
    };
    let key = applied.reply.session.unwrap_or(case.before.intake);
    let row = case.after.sessions.get(&key);
    hold(
        out,
        row.is_some_and(|row| row.name == name),
        "the session a request makes or finds has its name",
        || format!("{name:?}: {row:?}"),
    );
    let there = case.before.sessions.values().any(|row| row.name == name);
    hold(
        out,
        applied.reply.made != there,
        "a session is made only when there is none",
        || format!("{name:?} was there: {there}, {:?}", applied.reply),
    );
    if applied.reply.made {
        let kept = row.is_some_and(|row| row.lifetime == lifetime);
        hold(out, kept, WHERE, || format!("{row:?}"));
        tabs(case, key, None, asked, out);
    }
}
