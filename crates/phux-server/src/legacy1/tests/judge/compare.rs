//! The two descriptions side by side.

use std::collections::BTreeMap;

use super::plain::{Area, Name, Pane, Run, Server, Session, Shown, Tab, What};
use super::{Kind, Report};

/// The key the model gave each tab and each remote entry, by session and 1.x
/// id. What someone calls the same tab must not change under them.
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub(super) struct Keys {
    pub(super) tabs: BTreeMap<([u8; 16], [u8; 16]), [u8; 16]>,
    pub(super) entries: BTreeMap<([u8; 16], [u8; 16]), [u8; 16]>,
}

pub(super) fn compare(old: &Server<f32>, new: &Server<u16>) -> (Report, Keys) {
    let mut report = Report::default();
    let mut keys = Keys::default();
    let out = &mut report;
    out.unless(old.intake == new.intake, Kind::IntakeSession);
    for (key, was) in &old.sessions {
        match new.sessions.get(key) {
            Some(is) => session(*key, was, is, out, &mut keys),
            None => out.unless(was.may_be_gone, Kind::SessionMissing),
        }
    }
    for key in new.sessions.keys() {
        out.unless(old.sessions.contains_key(key), Kind::SessionInvented);
    }
    for (key, was) in &old.panes {
        match new.panes.get(key) {
            Some(is) => pane(was, is, out),
            None => out.add(Kind::PaneMissing),
        }
    }
    for key in new.panes.keys() {
        out.unless(old.panes.contains_key(key), Kind::PaneInvented);
    }
    for kind in &new.guessed {
        out.add(*kind);
    }
    for _ in 0..new.waiting {
        out.add(Kind::Waiting);
    }
    (report, keys)
}

fn session(
    key: [u8; 16],
    was: &Session<f32>,
    is: &Session<u16>,
    out: &mut Report,
    keys: &mut Keys,
) {
    // One that can't be read becomes one that can; which is not written down.
    let named = was.name == Name::Unreadable || was.name == is.name;
    out.unless(named, Kind::SessionName);
    out.unless(
        was.ends_when_empty == is.ends_when_empty,
        Kind::SessionLifetime,
    );
    out.unless(was.awaiting == is.awaiting, Kind::SessionAwaiting);
    out.unless(was.attrs == is.attrs, Kind::SessionAttributes);
    let order = matches(&was.tabs, &is.tabs);
    let mut last = None;
    for (at, found) in order.iter().enumerate() {
        let Some(found) = *found else {
            out.add(Kind::TabMissing);
            continue;
        };
        out.unless(last.is_none_or(|last| last < found), Kind::TabOrder);
        last = Some(found);
        let (was, is) = (&was.tabs[at], &is.tabs[found]);
        keys.tabs.insert((key, was.id), is.id);
        tab(key, was, is, out, keys);
    }
    let found = order.iter().flatten().count();
    for _ in found..is.tabs.len() {
        out.add(Kind::TabInvented);
    }
}

fn contents<D>(tab: &Tab<D>) -> Vec<&What> {
    let shown = tab.area.shown().into_iter();
    let mut all: Vec<_> = shown.map(|shown| &shown.what).collect();
    all.sort_unstable();
    all
}

/// Which tab of `is` each of `was` became: the one with the same things in
/// it, else the one in the same position if that is nobody else's.
fn matches(was: &[Tab<f32>], is: &[Tab<u16>]) -> Vec<Option<usize>> {
    let mut free: Vec<_> = (0..is.len()).collect();
    let mut found = vec![None; was.len()];
    for (at, tab) in was.iter().enumerate() {
        // Two tabs may show the same remote entry, so position decides first.
        let same = |other: &usize| contents(tab) == contents(&is[*other]);
        let best = free.iter().position(|other| *other == at && same(other));
        let best = best.or_else(|| free.iter().position(same));
        found[at] = best.map(|best| free.remove(best));
    }
    for (at, found) in found.iter_mut().enumerate() {
        if found.is_none() {
            let there = free.iter().position(|other| *other == at);
            *found = there.map(|there| free.remove(there));
        }
    }
    found
}

fn tab(session: [u8; 16], was: &Tab<f32>, is: &Tab<u16>, out: &mut Report, keys: &mut Keys) {
    out.unless(was.name == is.name, Kind::TabName);
    out.unless(was.locked == is.locked, Kind::TabLock);
    area(session, &was.area, &is.area, out, keys);
}

fn area(session: [u8; 16], was: &Area<f32>, is: &Area<u16>, out: &mut Report, keys: &mut Keys) {
    match (was, is) {
        (
            Area::Spot { strip, front },
            Area::Spot {
                strip: strip_is,
                front: front_is,
            },
        ) => {
            spot(session, (strip, *front), (strip_is, *front_is), out, keys);
        }
        (
            Area::Cut {
                side_by_side,
                divider,
                first,
                second,
            },
            Area::Cut {
                side_by_side: axis_is,
                divider: divider_is,
                first: first_is,
                second: second_is,
            },
        ) => {
            out.unless(side_by_side == axis_is, Kind::SplitDirection);
            out.unless(is_nearest(*divider, *divider_is), Kind::SplitDivider);
            area(session, first, first_is, out, keys);
            area(session, second, second_is, out, keys);
        }
        _ => out.add(Kind::SplitShape),
    }
}

/// Whether `share`, of ten thousand, is as near to `ratio` as one can be.
/// None is nothing or everything.
fn is_nearest(ratio: f32, share: u16) -> bool {
    let want = (f64::from(ratio) * 10_000.0).clamp(1.0, 9999.0);
    // Halfway between two, either will do.
    (1..=9999).contains(&share) && (want - f64::from(share)).abs() <= 0.500_001
}

fn spot(
    session: [u8; 16],
    (was, front): (&[Shown], usize),
    (is, front_is): (&[Shown], usize),
    out: &mut Report,
    keys: &mut Keys,
) {
    let what = |strip: &[Shown]| -> Vec<What> { strip.iter().map(|s| s.what.clone()).collect() };
    let (mut things, mut things_is) = (what(was), what(is));
    let at_front = things.get(front).cloned();
    let same_front = at_front == things_is.get(front_is).cloned();
    if things == things_is {
        // The same thing twice in a strip is told apart by where it is.
        out.unless(front == front_is, Kind::StackFront);
        for (was, is) in was.iter().zip(is) {
            if matches!(was.what, What::Remote(..)) {
                keys.entries.insert((session, was.id), is.id);
            }
        }
        return;
    }
    things.sort_unstable();
    things_is.sort_unstable();
    if things == things_is {
        out.add(Kind::StripOrder);
        out.unless(same_front, Kind::StackFront);
        return;
    }
    out.add(Kind::SpotContents);
    let remotes = |all: &[What]| -> Vec<What> {
        let remotes = all.iter().filter(|what| matches!(what, What::Remote(..)));
        remotes.cloned().collect()
    };
    out.unless(remotes(&things) == remotes(&things_is), Kind::RemoteEntry);
}

fn pane(was: &Pane, is: &Pane, out: &mut Report) {
    out.unless(was.session == is.session, Kind::PaneSession);
    out.unless(was.parent == is.parent, Kind::PaneParent);
    let runs_in = is.runs_in.iter().all(|key| was.runs_in.contains(key));
    out.unless(runs_in, Kind::PaneRunsIn);
    out.unless(was.name == is.name, Kind::PaneName);
    out.unless(was.program == is.program, Kind::PaneProgram);
    out.unless(was.kept == is.kept, Kind::PaneEndPolicy);
    out.unless(was.facts == is.facts, Kind::PaneFacts);
    if was.shown != is.shown {
        let in_tab = |pane: &Pane| pane.shown == super::plain::Place::InTab;
        out.add(if in_tab(was) == in_tab(is) {
            Kind::PaneWhyNotShown
        } else {
            Kind::PaneShown
        });
    }
    match (&was.run, &is.run) {
        (Some(was), Some(is)) => run(was, is, out),
        (Some(_), None) => out.add(Kind::RunMissing),
        (None, Some(_)) => out.add(Kind::RunInvented),
        (None, None) => {}
    }
}

fn run(was: &Run, is: &Run, out: &mut Report) {
    out.unless(was.number == is.number, Kind::RunNumber);
    out.unless(was.state == is.state, Kind::RunState);
    let ended = is
        .ended
        .first()
        .map_or(was.ended.is_empty(), |ending| was.ended.contains(ending));
    out.unless(ended, Kind::RunOutcome);
    out.unless(was.at.is_some() == is.at.is_some(), Kind::RunEndTime);
    out.unless(was.process == is.process, Kind::RunProcess);
}
