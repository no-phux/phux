//! Promises about a whole history: what someone asked for once holds until it
//! is done, whatever happens in between.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::block::{
    Block, BlockKey, CreatorGeneration, CreatorName, Effect, EndsWith, ExternalId, Home, Op, Reach,
    Run, RunId, RunState, StartNow, StopBy,
};

use super::{Case, Faults, hold};

type RunKey = (BlockKey, RunId);
type Id = (CreatorName, ExternalId);

/// What one host was asked for and has given out.
#[derive(Default)]
pub struct Memory {
    /// Runs someone wants stopped, and whether at once.
    stops: BTreeMap<RunKey, bool>,
    /// Who has had each run that may be going: always someone later.
    holders: BTreeMap<RunKey, (CreatorName, CreatorGeneration)>,
    /// What a person chose for something, by its creator's id.
    chosen: BTreeMap<Id, Reach>,
    /// Blocks whose key another host chose, and may choose again.
    given: BTreeSet<BlockKey>,
    /// Blocks whose id was forgotten.
    forgotten: BTreeSet<BlockKey>,
}

const STOP: &str = "a stop is never lost";

impl Memory {
    pub fn was_given(&self, key: BlockKey) -> bool {
        self.given.contains(&key)
    }

    pub fn check(&mut self, case: &Case<'_>, out: &mut Faults) {
        if let Op::Open {
            block, on: None, ..
        } = case.op
        {
            self.given.extend(block.key);
        }
        self.stops(case, out);
        self.holders(case, out);
        self.choices(case, out);
        self.old_requests(case, out);
    }

    fn stops(&mut self, case: &Case<'_>, out: &mut Faults) {
        match case.op {
            Op::StopRun { block, run, force } if here(case.before.blocks.get(block)) => {
                *self.stops.entry((*block, *run)).or_default() |= force;
            }
            // Someone who may know says that it is over.
            Op::RunEnded { block, run, .. } => {
                self.stops.remove(&(*block, *run));
            }
            Op::Withdraw { block, .. } => self.stops.retain(|(key, _), _| key != block),
            // Nobody has it, and there is no process to look for.
            Op::RunLost { block, run } => {
                let stop = case.before.stops.get(&(*block, *run));
                if stop.is_some_and(|stop| stop.run.proc.is_none()) {
                    self.stops.remove(&(*block, *run));
                }
            }
            _ => {}
        }
        for (key, stop) in &case.after.stops {
            *self.stops.entry(*key).or_default() |= stop.force;
        }
        for (key, force) in &self.stops {
            let waits = case
                .after
                .stops
                .get(key)
                .is_some_and(|stop| stop.force == *force);
            let own = case
                .after
                .blocks
                .get(&key.0)
                .and_then(|block| run_of(block, key.1));
            let known = own.is_some_and(|run| {
                let by = if *force {
                    StopBy::Force
                } else {
                    StopBy::Asking
                };
                let state = matches!(run.state, RunState::Stopping | RunState::Lost);
                state && run.stop == Some(by.into())
            });
            hold(out, waits || known, STOP, || {
                format!("{key:?} (at once: {force}) is {own:?} after {:?}", case.op)
            });
            Self::told(case, *key, *force, out);
        }
    }

    /// Whoever comes to have a run that must stop hears it at once. So does the
    /// server when it finds a process of its own that nobody has any more.
    fn told(case: &Case<'_>, key: RunKey, force: bool, out: &mut Faults) {
        let had = |view: &super::view::View| {
            let own = view
                .blocks
                .get(&key.0)
                .and_then(|block| run_of(block, key.1));
            let stop = view.stops.get(&key).map(|stop| &*stop.run);
            stop.or(own).map(|run| (run.generation, run.state))
        };
        let (Some(was), Some(is)) = (had(case.before), had(case.after)) else {
            return;
        };
        let taken = was.0 != is.0 && is.1 == RunState::Stopping;
        let own = case.before.blocks.get(&key.0);
        let found = matches!(case.op, Op::RunLost { block, run } if (*block, *run) == key)
            && own.is_some_and(|own| {
                let process = own.run.as_ref().is_some_and(|run| run.proc.is_some());
                process && own.facts.ends_with == EndsWith::Server
            });
        if !taken && !found {
            return;
        }
        let effects = case.applied.iter().flat_map(|applied| &applied.effects);
        let told = effects.filter(|effect| {
            matches!(effect, Effect::Stop { block, run, generation, force: at_once, .. }
                if (block.block, *run, *generation, *at_once) == (key.0, key.1, is.0, force))
        });
        let told = told.count();
        let who = if found {
            "the server"
        } else {
            "its new holder"
        };
        hold(out, told == 1, STOP, || {
            format!(
                "{who} was told {told} times to stop {key:?} by {:?}",
                case.op
            )
        });
    }

    fn holders(&mut self, case: &Case<'_>, out: &mut Faults) {
        let own = case.after.blocks.values().filter(|block| here(Some(block)));
        let own = own.filter_map(|block| {
            let run = block.run.as_ref()?;
            let going = run.state.may_be_running();
            going.then(|| {
                (
                    (block.key, run.id),
                    (block.made_by.creator.clone(), run.generation),
                )
            })
        });
        let stops = case.after.stops.iter();
        let stops = stops.map(|(key, stop)| (*key, (stop.creator.clone(), stop.run.generation)));
        let now: BTreeMap<_, _> = own.chain(stops).collect();
        for (key, (creator, generation)) in &now {
            let Some((whose, had)) = self.holders.get(key) else {
                continue;
            };
            hold(
                out,
                creator == whose && generation >= had,
                "nobody gets a run back that is not theirs",
                || format!("{key:?} went from {whose} {had:?} to {creator} {generation:?}"),
            );
        }
        self.holders = now;
    }

    /// Who may see something is what a person last chose, if one did.
    fn choices(&mut self, case: &Case<'_>, out: &mut Faults) {
        let announced = matches!(case.op, Op::Open { block, .. }
            if block.start == StartNow::AlreadyRunning);
        for block in case.after.blocks.values().filter(|block| here(Some(block))) {
            let Some(id) = &block.external else { continue };
            let id = (block.made_by.creator.clone(), id.clone());
            let was = case.before.blocks.get(&block.key);
            let back = was.is_none();
            if let Some(chosen) = self.chosen.get(&id).filter(|_| back) {
                // Whoever opens it again may only keep it to fewer.
                let fewer = !announced && block.reach == Reach::OwnerOnly;
                hold(
                    out,
                    block.reach == *chosen || fewer,
                    "its creator does not undo who a person lets see something",
                    || format!("{chosen:?} was chosen for {id:?}, now {:?}", block.reach),
                );
            }
            if block.chosen.reach && !(back && announced) {
                self.chosen.insert(id, block.reach);
            }
        }
    }

    /// An id is forgotten together with its key: nothing sent before that
    /// brings either back.
    fn old_requests(&mut self, case: &Case<'_>, out: &mut Faults) {
        for (name, was) in &case.before.externals {
            if !case.after.externals.contains_key(name) {
                self.forgotten.insert(was.block);
                // Forgotten too: it is shown to fewer now, not to more.
                if was.reach == Some(Reach::Granted) {
                    self.chosen.remove(name);
                }
            }
        }
        let back = self.forgotten.iter().find(|key| {
            let mut ids = case.after.externals.values();
            case.after.blocks.contains_key(key) || ids.any(|id| id.block == **key)
        });
        hold(
            out,
            back.is_none(),
            "a block whose id was forgotten never comes back under its key",
            || format!("{back:?} is back by {:?}", case.op),
        );
    }
}

fn here(block: Option<&Block>) -> bool {
    block.is_some_and(|block| block.home == Home::Here)
}

fn run_of(block: &Block, id: RunId) -> Option<&Run> {
    let run = block.run.as_deref()?;
    (run.id == id && run.state.may_be_running()).then_some(run)
}
