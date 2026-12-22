//! A whole layout from a client of 1.x: exactly these tabs, and exactly these
//! entries of other hosts.

use phux_core::SessionKey;
use phux_core::block::{ArrangedTab, Effect, Home, Op, RemoteEntry, Tab, Why};

use super::places::WHERE;
use super::tree::Tree;
use super::{Case, Faults, hold};

pub fn check(case: &Case<'_>, out: &mut Faults) {
    let Op::SessionArrange {
        session,
        seen,
        tabs: asked,
        remote,
    } = case.op
    else {
        return;
    };
    let order = case.before.sessions[session].tabs.iter();
    let now = order.map(|key| (*key, case.before.tabs[key].revision));
    hold(
        out,
        now.eq(seen.iter().copied()),
        "an old layout replaces only what its client saw",
        || format!("saw {seen:?}, met {:?}", case.before.tabs),
    );
    tabs(case, *session, asked, out);
    entries(case, *session, remote, out);
}

/// A whole layout: these tabs in this order, and what it leaves out is in no
/// tab.
fn tabs(case: &Case<'_>, session: SessionKey, asked: &[ArrangedTab], out: &mut Faults) {
    // It may have been the last thing an ephemeral session held.
    let Some(row) = case.after.sessions.get(&session) else {
        return;
    };
    let order = &row.tabs;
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
        if !case.after.blocks.contains_key(key) {
            continue;
        }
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

/// The entries listed are here, as listed, in a tab. The others of this
/// session are not, and nobody is told: nothing safe can be sent.
fn entries(case: &Case<'_>, session: SessionKey, listed: &[RemoteEntry], out: &mut Faults) {
    const ENTRIES: &str = "an old layout is the only place its remote entries exist";
    for entry in listed {
        let is = case.after.blocks.get(&entry.key);
        let home = Home::Unmatched {
            host_name: entry.host_name.clone(),
            old_id: entry.old_id,
        };
        let new = !case.before.blocks.contains_key(&entry.key);
        let fine = is.is_some_and(|is| {
            is.home == home
                && is.session == session
                && case.after.spots.contains_key(&is.key)
                && (!new || (is.made_by.known == entry.made_by && is.run.is_none()))
        });
        hold(out, fine, ENTRIES, || format!("{entry:?} became {is:?}"));
    }
    let left = case.after.blocks.values().find(|block| {
        block.session == session
            && matches!(block.home, Home::Unmatched { .. })
            && !listed.iter().any(|entry| entry.key == block.key)
    });
    hold(out, left.is_none(), ENTRIES, || {
        format!("{left:?} was not listed")
    });
    let effects: &[Effect] = case.applied.map_or(&[], |applied| &applied.effects);
    hold(out, effects.is_empty(), ENTRIES, || format!("{effects:?}"));
}
