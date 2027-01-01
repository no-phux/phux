//! Undo brings back exactly what was there, or refuses.

use phux_core::block::{Block, CloseTarget, Op, Session, Tab, TabKey};
use phux_core::{Revision, SessionKey, SessionLifetime};

use super::{Case, Faults, Undone, hold};

const EXACT: &str = "undo brings back exactly what was there";
const REFUSES: &str = "undo is refused once what it touched has changed";

/// A tab without its version.
pub fn tab(tab: &Tab) -> Tab {
    Tab {
        revision: Revision::ZERO,
        ..tab.clone()
    }
}

/// What organizing can change of a session.
pub fn session(row: &Session) -> impl PartialEq + std::fmt::Debug + use<> {
    (
        row.name.clone(),
        row.lifetime,
        row.awaiting,
        row.place,
        row.tabs.clone(),
        row.attrs.project_link.clone(),
    )
}

/// Give back each field of a session that was changed, but for its order.
pub fn give_session(then: &Session, left: &Session, to: &mut Session) {
    give_back(&then.name, &left.name, &mut to.name);
    give_back(&then.lifetime, &left.lifetime, &mut to.lifetime);
    give_back(&then.awaiting, &left.awaiting, &mut to.awaiting);
    give_back(&then.place, &left.place, &mut to.place);
    let project = &mut to.attrs.known.project_link;
    give_back(&then.attrs.project_link, &left.attrs.project_link, project);
}

pub fn give_tab(then: &Tab, left: &Tab, to: &mut Tab) {
    give_back(&then.session, &left.session, &mut to.session);
    give_back(&then.name, &left.name, &mut to.name);
    give_back(&then.locked, &left.locked, &mut to.locked);
    give_back(&then.layout, &left.layout, &mut to.layout);
}

fn give_back<T: PartialEq + Clone>(then: &T, left: &T, to: &mut T) {
    if then != left {
        to.clone_from(then);
    }
}

/// The tabs both lists have, in the order of the first.
fn common(order: &[TabKey], other: &[TabKey]) -> Vec<TabKey> {
    let both = order.iter().filter(|key| other.contains(key));
    both.copied().collect()
}

/// What organizing can change of a block.
pub fn block(row: &Block) -> impl PartialEq + std::fmt::Debug + use<> {
    (
        row.session,
        row.name.clone(),
        row.reach,
        row.detached.clone(),
        row.chosen.clone(),
    )
}

pub fn give(then: &Block, left: &Block, to: &mut Block) {
    // One place, though two fields.
    if (then.session, &then.detached) != (left.session, &left.detached) {
        to.session = then.session;
        to.detached.clone_from(&then.detached);
    }
    give_back(&then.name, &left.name, &mut to.name);
    give_back(&then.reach, &left.reach, &mut to.reach);
    give_back(&then.chosen, &left.chosen, &mut to.chosen);
}

pub fn check(case: &Case<'_>, out: &mut Faults) {
    if let Op::UndoClose { .. } = case.op {
        undo_close(case, out);
    }
    if !matches!(case.op, Op::Undo { .. }) {
        return;
    }
    let Some(undone) = case.undone else {
        hold(out, false, "only what was done is undone", || {
            format!("{:?}", case.op)
        });
        return;
    };
    let opens = matches!(
        undone.op,
        Op::Open { .. } | Op::TabOpen { .. } | Op::Close { .. } | Op::RunAgain { .. }
    );
    hold(out, !opens, "only organizing is undone", || {
        format!("{:?}", undone.op)
    });
    restored(case, &undone, out);
}

/// Whether each field the request changed is in `row` as it is in `want`:
/// giving it back once more changes nothing.
fn agrees<T: PartialEq + Clone>(
    row: Option<&T>,
    want: &T,
    other: &T,
    give: impl Fn(&T, &T, &mut T),
) -> bool {
    row.is_some_and(|row| {
        let mut same = row.clone();
        give(want, other, &mut same);
        same == *row
    })
}

/// Every field the request changed was still as it left it, and is now as it
/// found it. What else changed since is judged as any edit is.
fn restored(case: &Case<'_>, undone: &Undone<'_>, out: &mut Faults) {
    let (then, left) = (undone.before, undone.after);
    let (met, is) = (case.before, case.after);
    for key in undone.tabs() {
        let (met, is) = (met.tabs.get(&key), is.tabs.get(&key));
        let whole = |row: Option<&Tab>| row.map(tab);
        let (stood, back) = match (then.tabs.get(&key), left.tabs.get(&key)) {
            (Some(then), Some(left)) => (
                agrees(met, left, then, give_tab),
                agrees(is, then, left, give_tab),
            ),
            (then, left) => (whole(met) == whole(left), whole(is) == whole(then)),
        };
        hold(out, stood, REFUSES, || format!("met {met:?}"));
        hold(out, back, EXACT, || {
            format!("{is:?} instead of {:?}", then.tabs.get(&key))
        });
    }
    for key in undone.sessions() {
        sessions(case, undone, key, out);
    }
    for key in undone.blocks() {
        let (then, left) = (&then.blocks[&key], &left.blocks[&key]);
        let (met, is) = (met.blocks.get(&key), is.blocks.get(&key));
        let stood = agrees(met, left, then, give);
        hold(out, stood, REFUSES, || format!("met {met:?}"));
        hold(out, agrees(is, then, left, give), EXACT, || {
            format!("{is:?} instead of {then:?}")
        });
    }
}

fn sessions(case: &Case<'_>, undone: &Undone<'_>, key: SessionKey, out: &mut Faults) {
    let then = &undone.before.sessions[&key];
    let met = case.before.sessions.get(&key);
    let is = case.after.sessions.get(&key);
    // Made to end when empty again, and empty by now, it ends.
    let ephemeral = |row: &Session| row.lifetime == SessionLifetime::Ephemeral;
    let ends = (ephemeral(then) || met.is_some_and(ephemeral)) && case.after.is_empty(key);
    let Some(left) = undone.after.sessions.get(&key) else {
        // One that had ended comes back whole.
        let whole = is.is_some_and(|is| {
            let mut was = then.clone();
            (was.view, was.revision) = (is.view, is.revision);
            was == *is
        });
        hold(out, met.is_none(), REFUSES, || format!("met {met:?}"));
        hold(out, whole || (is.is_none() && ends), EXACT, || {
            format!("{is:?} is not {then:?}")
        });
        return;
    };
    let order = |a: Option<&Session>, b: &Session| {
        a.is_some_and(|a| common(&a.tabs, &b.tabs) == common(&b.tabs, &a.tabs))
    };
    let reordered = then.tabs != left.tabs;
    let stood = agrees(met, left, then, give_session) && (!reordered || order(met, left));
    hold(out, stood, REFUSES, || {
        format!("met {met:?}, left {left:?}")
    });
    let back = agrees(is, then, left, give_session) && (!reordered || order(is, then));
    hold(out, back || (is.is_none() && ends), EXACT, || {
        format!("{is:?} instead of {then:?}")
    });
}

/// Taking back a close leaves everything as it was, with that one mark gone.
fn undo_close(case: &Case<'_>, out: &mut Faults) {
    let mut want = case.before.clone();
    let gone = case.before.closes.iter();
    let gone: Vec<_> = gone
        .filter(|(key, _)| !case.after.closes.contains_key(key))
        .collect();
    for (key, close) in &gone {
        want.closes.remove(key);
        let holds = want.session_of(close.target);
        if let Some(session) = holds.and_then(|key| want.sessions.get_mut(&key)) {
            session.view = case.after.sessions[&session.key].view;
        }
    }
    hold(out, gone.len() == 1 && want == *case.after, EXACT, || {
        format!("{gone:?} undone, {:?} left", case.after)
    });
    // Nothing is undone behind the back of whoever may not.
    let barred = case.ask.barred.as_ref();
    let mut taken = gone
        .iter()
        .flat_map(|(_, close)| case.before.taken_by(close.target));
    let kept = barred.is_none_or(|(verb, on)| {
        let bars = |key| *on == phux_core::block::Record::Block(key);
        let named = |key| gone[0].1.target == CloseTarget::Block(key);
        *verb != phux_core::Verb::Terminate
            || !taken.any(|key| {
                let guest = super::view::is_guest(&case.before.blocks[&key]);
                bars(key) && (named(key) || !guest)
            })
    });
    hold(
        out,
        kept,
        "undoing a close needs the right to close",
        || format!("{gone:?} undone, barred {barred:?}"),
    );
}
