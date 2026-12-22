//! What only a memory of the whole history can judge: retries, numbers that
//! never come back, and what a restart decides.

use phux_core::InstanceId;
use phux_core::block::{
    Applied, BlockKey, EndsWith, Fate, Home, Model, Op, Receipt, Refusal, RunId, RunState,
    Withdrawn,
};
use serde_json::{Map, Value};

use super::super::machine::Machine;
use super::view::{View, is_live};
use super::{Case, Faults, hold};

pub fn remember(machine: &mut Machine, before: &View, after: &View, out: &mut Faults) {
    for block in after.blocks.values() {
        let own = *machine.aliases.entry(block.alias).or_insert(block.key);
        hold(
            out,
            own == block.key,
            "a number is never given out twice",
            || format!("{:?} was {own:?}, is {:?}", block.alias, block.key),
        );
        let was = before.blocks.get(&block.key);
        let was = was.and_then(|was| was.run.as_ref()).map(|run| run.id);
        let is = block.run.as_ref().map(|run| run.id);
        // Another host numbers the runs of its own blocks.
        let Some(is) = is.filter(|is| block.home == Home::Here && Some(*is) != was) else {
            continue;
        };
        // Once a run is known to be over, nobody has a word left to say about
        // it, and a block without an id of its own may count from one again.
        let settled = was.is_none() && !before.stops.contains_key(&(block.key, is));
        hold(
            out,
            machine.runs.insert((block.key, is)) || (settled && block.external.is_none()),
            "a run number never means two runs",
            || format!("run {is:?} of {:?} began again", block.key),
        );
    }
}

/// The answer to a request sent again while its first answer is kept.
pub fn retried(
    again: &Result<Applied, Refusal>,
    first: &Applied,
    op_changed: bool,
    out: &mut Faults,
) {
    // Its creator took back a name in it: it is not the same request now.
    if again == &Err(Refusal::Reused) && op_changed {
        return;
    }
    let same = again.as_ref().is_ok_and(|again| {
        let quiet = &again.transition;
        again.replayed
            && again.reply == first.reply
            && again.operation == first.operation
            && again.effects.is_empty()
            && quiet.deltas.is_empty()
            && quiet.events.is_empty()
            && quiet.receipt.is_none()
    });
    hold(
        out,
        same,
        "a retry gets the first answer and changes nothing",
        || format!("{again:?}, first {first:?}"),
    );
}

/// A report has no receipt. Heard twice, it still counts once.
pub fn reported_twice(before: &View, after: &View, out: &mut Faults) {
    hold(
        out,
        before == after,
        "a report heard twice counts once",
        || format!("before {before:?}\n  after {after:?}"),
    );
}

/// What a new server makes of the runs it finds. What lives elsewhere, such
/// as an agent without a terminal, is neither ended nor lost.
pub fn fates(view: &View, server: InstanceId, fates: &[(BlockKey, RunId, Fate)], out: &mut Faults) {
    for block in view.blocks.values().filter(|block| is_live(block)) {
        let Some(run) = &block.run else {
            continue;
        };
        let fate = fates.iter().find(|(key, _, _)| *key == block.key);
        let fate = fate.map(|(_, id, fate)| (*id, *fate));
        let held = block.home == Home::Here && block.facts.ends_with == EndsWith::Server;
        let want = match (&run.proc, run.state) {
            _ if run.server == server => None,
            _ if !held => Some(Fate::Stays),
            (Some(proc), _) => Some(Fate::Ask(proc.known)),
            (None, RunState::Lost) => Some(Fate::Stays),
            (None, RunState::Starting) => Some(Fate::Lost),
            (None, _) => Some(Fate::Ended),
        };
        hold(
            out,
            fate == want.map(|want| (run.id, want)),
            "a restart neither forgets nor ends what lives elsewhere",
            || format!("{fate:?}, not {want:?}, for {block:?}"),
        );
    }
}

/// What answers kept for retries still say about a block its creator took
/// back. Only one that is not shared any more is forgotten, and then by all of
/// them; nothing else in them changes, whatever the reason.
pub fn receipts(case: &Case<'_>, before: &Model, after: &Model, out: &mut Faults) {
    let Op::Withdraw { block, why } = case.op else {
        return;
    };
    let kept = |model: &Model| -> Vec<Receipt> { model.clone().into_rows().receipts };
    let (was, is) = (kept(before), kept(after));
    let private = *why == Withdrawn::NotShared;
    let want = was.iter().map(|receipt| {
        let mut row = serde_json::to_value(receipt).unwrap();
        if private {
            forget(&mut row, *block);
        }
        row
    });
    let is = is
        .iter()
        .map(|receipt| serde_json::to_value(receipt).unwrap());
    let is: Vec<_> = is.collect();
    let want: Vec<_> = want.collect();
    let wrong = want.iter().zip(&is).find(|(want, is)| want != is);
    hold(
        out,
        wrong.is_none() && want.len() == is.len(),
        "a name is forgotten everywhere when a block is not shared, and only then",
        || format!("{why:?} of {block:?}: {wrong:?}"),
    );
}

/// Take a block's name out of a stored receipt: where it was opened with one,
/// named, or is given back one by the undo, and where someone is said to work
/// for it.
fn forget(receipt: &mut Value, block: BlockKey) {
    let key = Value::from(block.to_string());
    let opened = receipt["reply"]["blocks"].as_array().cloned();
    let mut opened = opened.unwrap_or_default().into_iter();
    let mut visit = |row: &mut Map<String, Value>| {
        // A block to open, in the order the reply lists them.
        if row.contains_key("options_digest") {
            let its = opened.next();
            if its.is_some_and(|its| its["block"] == key) {
                row.insert("name".to_owned(), Value::Null);
            }
        }
        if let Some(Value::Object(rename)) = row.get_mut("block_rename")
            && rename["block"] == key
        {
            rename.insert("name".to_owned(), Value::Null);
        }
        // Whom it works for, by its name at the time.
        let party = row.get("party").map(|party| &party["block"]["block"]);
        if party == Some(&key) {
            row.insert("label".to_owned(), Value::Null);
        }
        // Left out where nothing changed.
        if let Some(Value::Object(change)) = row.get_mut("block")
            && change.get("key") == Some(&key)
        {
            change.remove("name");
        }
    };
    each_object(&mut receipt["op"], &mut visit);
    each_object(&mut receipt["undo"], &mut visit);
}

/// Every object in a value, the outer before the inner, lists in order.
fn each_object(value: &mut Value, visit: &mut impl FnMut(&mut Map<String, Value>)) {
    match value {
        Value::Object(row) => {
            visit(row);
            // `first` of a split before `second`, whatever order they are in.
            let mut names: Vec<_> = row.keys().cloned().collect();
            names.sort_unstable();
            for name in names {
                if let Some(value) = row.get_mut(&name) {
                    each_object(value, visit);
                }
            }
        }
        Value::Array(rows) => rows.iter_mut().for_each(|row| each_object(row, visit)),
        _ => {}
    }
}
