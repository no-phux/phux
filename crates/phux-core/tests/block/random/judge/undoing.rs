//! Undo brings back exactly what was there, or refuses.

use phux_core::Revision;
use phux_core::block::{Block, CloseTarget, Op, Session, Tab};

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
        row.tabs.clone(),
        row.attrs.project_link.clone(),
    )
}

pub fn give_session(from: &Session, to: &mut Session) {
    to.name.clone_from(&from.name);
    to.lifetime = from.lifetime;
    to.awaiting = from.awaiting;
    to.tabs.clone_from(&from.tabs);
    to.attrs.project_link.clone_from(&from.attrs.project_link);
}

/// What organizing can change of a block.
pub fn block(row: &Block) -> impl PartialEq + std::fmt::Debug + use<> {
    (
        row.session,
        row.name.clone(),
        row.reach,
        row.detached.clone(),
    )
}

pub fn give(from: &Block, to: &mut Block) {
    to.session = from.session;
    to.name.clone_from(&from.name);
    to.reach = from.reach;
    to.detached.clone_from(&from.detached);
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

fn restored(case: &Case<'_>, undone: &Undone<'_>, out: &mut Faults) {
    let (then, left) = (undone.before, undone.after);
    for key in undone.tabs() {
        let of = |tabs: Option<&Tab>| tabs.map(tab);
        let met = of(case.before.tabs.get(&key));
        hold(out, met == of(left.tabs.get(&key)), REFUSES, || {
            format!("met {met:?}")
        });
        let is = of(case.after.tabs.get(&key));
        hold(out, is == of(then.tabs.get(&key)), EXACT, || {
            format!("{is:?} instead of {:?}", then.tabs.get(&key))
        });
    }
    for key in undone.sessions() {
        let met = case.before.sessions.get(&key).map(session);
        hold(
            out,
            met == left.sessions.get(&key).map(session),
            REFUSES,
            || format!("met {met:?}"),
        );
        // Made to end when empty again, and empty by now, it ends.
        let ends = then.is_ephemeral(key) && case.after.is_empty(key);
        let is = case.after.sessions.get(&key).map(session);
        hold(
            out,
            is == then.sessions.get(&key).map(session) || (is.is_none() && ends),
            EXACT,
            || format!("{is:?} instead of {:?}", then.sessions.get(&key)),
        );
        // One that had ended comes back whole.
        if !case.before.sessions.contains_key(&key)
            && let Some(is) = case.after.sessions.get(&key)
        {
            let mut was = then.sessions[&key].clone();
            (was.view, was.revision) = (is.view, is.revision);
            hold(out, was == *is, EXACT, || format!("{is:?} is not {was:?}"));
        }
    }
    for key in undone.blocks() {
        let met = case.before.blocks.get(&key).map(block);
        hold(
            out,
            met == left.blocks.get(&key).map(block),
            REFUSES,
            || format!("met {met:?}"),
        );
        let is = case.after.blocks.get(&key).map(block);
        hold(out, is == then.blocks.get(&key).map(block), EXACT, || {
            format!("{is:?} instead of {:?}", then.blocks.get(&key))
        });
    }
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
