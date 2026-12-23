//! When a creator's own id may be forgotten.

use phux_core::block::{External, Model, Op};

use super::{Case, Faults, hold};

pub const FORGOTTEN: &str = "an id is forgotten only when nobody can miss it";

/// Whether nobody can miss an id: its block left 90 days ago, by itself, and
/// nothing asks about it any more. Kept answers are judged by themselves.
pub fn forgettable(case: &Case<'_>, id: &External) -> bool {
    let days = 90 * 24 * 3600 * 1000;
    let long = id.left.is_some_and(|left| case.now.0 >= left.0 + days);
    let mut stops = case.before.stops.keys();
    matches!(case.op, Op::ForgetIds { .. })
        && long
        && id.closed.is_none()
        && !id.unshared
        && !case.before.blocks.contains_key(&id.block)
        && !stops.any(|(block, _)| *block == id.block)
}

/// As many go as were asked for, the oldest first.
pub fn forgotten(case: &Case<'_>, before: &Model, out: &mut Faults) {
    let Op::ForgetIds { at_most } = case.op else {
        return;
    };
    // An answer kept for a retry may still name its block.
    let answers = before.clone().into_rows().receipts;
    let answers = answers
        .iter()
        .map(|row| serde_json::to_string(row).unwrap());
    let answers: String = answers.collect();
    let named = |id: &External| answers.contains(&id.block.to_string());
    let before = case.before.externals.iter();
    let (went, stayed): (Vec<_>, Vec<_>) = before
        .filter(|(_, id)| forgettable(case, id))
        .partition(|(name, _)| !case.after.externals.contains_key(*name));
    let most = usize::try_from(*at_most).unwrap();
    let newest = went.iter().map(|(_, id)| id.left).max();
    let older = stayed.iter().filter(|(_, id)| Some(id.left) < newest);
    let skipped = older.filter(|(_, id)| !named(id));
    hold(
        out,
        went.len() <= most && skipped.count() == 0,
        "ids go oldest first, and not more than asked",
        || format!("{went:?} went and {stayed:?} stayed, of {most}"),
    );
    let could = stayed.iter().filter(|(_, id)| !named(id));
    hold(
        out,
        went.len() == most || could.count() == 0,
        "what nobody can miss is forgotten",
        || format!("{stayed:?} stayed, {} went, of {most}", went.len()),
    );
}
