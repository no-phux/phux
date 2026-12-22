//! A run given to a registration that proved it is its own.
//!
//! A proof says who someone is. It does not say that the run is still there,
//! and the one it was taken from may go on talking.

use phux_core::Actor;
use phux_core::block::{Effect, Home, Model, Op, RunState};

use super::{Case, Faults, hold};

/// What `before` and `after` hold beyond the records laid open.
pub fn check(case: &Case<'_>, before: &Model, after: &Model, out: &mut Faults) {
    let Op::HandOver {
        block,
        run,
        generation,
    } = case.op
    else {
        return earlier(case, out);
    };
    let own = case.before.blocks.get(block);
    let stop = case.before.stops.get(&(*block, *run));
    let had = own.and_then(|own| {
        let had = own.run.as_ref().filter(|had| had.id == *run)?;
        (own.home == Home::Here).then_some((&own.made_by.creator, had.generation))
    });
    let had = stop
        .map(|stop| (&stop.creator, stop.run.generation))
        .or(had);
    let right = had.is_some_and(|(creator, had)| {
        let live = case.creators.get(creator);
        had < *generation && live.is_some_and(|live| live.contains(generation))
    });
    hold(
        out,
        right && case.ask.caller.actor == Actor::system(),
        "only the server gives a run of this host away, to someone later who is here",
        || format!("{:?} by {:?}, had: {had:?}", case.op, case.ask.caller),
    );

    let to_look_at = |model: &Model| -> Vec<_> {
        let fates = model.after_restart(case.server);
        fates.map(|fate| format!("{fate:?}")).collect()
    };
    let (was, is) = (to_look_at(before), to_look_at(after));
    hold(
        out,
        was == is,
        "a proof hides no run from the look a new server takes",
        || format!("{was:?} became {is:?} by {:?}", case.op),
    );

    let own = own.and_then(|block| block.run.as_ref());
    let own = own.filter(|own| own.id == *run && own.state == RunState::Stopping);
    let must_stop = own.is_some() || case.before.stops.contains_key(&(*block, *run));
    let effects = case.applied.iter().flat_map(|applied| &applied.effects);
    let told = effects.filter(|effect| {
        matches!(effect, Effect::Stop { block: its, run: id, generation: to, .. }
            if (its.block, *id, *to) == (*block, *run, *generation))
    });
    let told = told.count();
    hold(
        out,
        told == usize::from(must_stop),
        "who is given a run that must stop is told so, once",
        || format!("told {told} times about {block:?} {run:?}"),
    );
}

/// An earlier registration decides nothing about a run that a later one has
/// had, whether that one is still here or not.
fn earlier(case: &Case<'_>, out: &mut Faults) {
    let Some(by) = &case.ask.caller.creator else {
        return;
    };
    let (Op::RunStarted { block, .. }
    | Op::RunResumed { block, .. }
    | Op::RunEnded { block, .. }
    | Op::RunLost { block, .. }
    | Op::RunSaved { block, .. }
    | Op::Withdraw { block, .. }) = case.op
    else {
        return;
    };
    let own = case.before.blocks.get(block);
    let own = own.filter(|own| own.made_by.creator == by.name);
    let own = own.and_then(|own| own.run.as_deref());
    let own = own.filter(|run| run.state.may_be_running());
    // Taking the block back also settles what waits to stop.
    let stops = case.before.stops.values();
    let stops = stops.filter(|stop| {
        let named = match case.op {
            Op::RunStarted { run, .. }
            | Op::RunResumed { run, .. }
            | Op::RunEnded { run, .. }
            | Op::RunLost { run, .. } => stop.run.id == *run,
            _ => matches!(case.op, Op::Withdraw { .. }),
        };
        named && stop.block == *block && stop.creator == by.name
    });
    let mut runs = own.into_iter().chain(stops.map(|stop| &*stop.run));
    let later = runs.find(|run| run.generation > by.generation);
    hold(
        out,
        later.is_none(),
        "an earlier registration decides nothing about a run a later one has had",
        || format!("{by:?} did {:?} to {later:?}", case.op),
    );
}
