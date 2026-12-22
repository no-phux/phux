//! Starting, stopping, and what creators report about their runs.

use super::answer::{Delta, Effect, Gone, Refusal};
use super::close::{may_be_running, only_unshown};
use super::work::Work;
use crate::activation::ProcIdentity;
use crate::actor::Verb;
use crate::block::facts::EndsWith;
use crate::block::names::CreatorName;
use crate::block::open::{Kept, Open};
use crate::block::record::{Block, Home, OnEnd};
use crate::block::request::{Op, Withdrawn};
use crate::block::rule::Record;
use crate::block::run::{CloseTarget, Outcome, Run, RunState};
use crate::keys::{BlockKey, CreatorGeneration, Revision, RunId};

impl Work<'_> {
    pub(super) fn run_op(&mut self, op: &Op) -> Result<(), Refusal> {
        match op {
            Op::StopRun { block, run, force } => self.stop_run(*block, *run, *force),
            Op::RunAgain {
                block,
                expected,
                options_digest,
            } => {
                let options = options_digest.map(|digest| Delta::PutOptions(*block, digest));
                self.beside.extend(options);
                self.run_again(*block, *expected)
            }
            Op::StartAgain {
                block,
                run,
                generation,
            } => self.start_again(*block, *run, *generation),
            Op::RunStarted {
                block,
                run,
                generation,
                proc,
            } => self.run_started(*block, *run, *generation, *proc),
            Op::RunResumed {
                block,
                run,
                generation,
                proc,
            } => self.run_resumed(*block, *run, *generation, *proc),
            Op::RunEnded {
                block,
                run,
                outcome,
            } => self.run_ended(*block, *run, outcome),
            Op::RunLost { block, run } => {
                if self.stop_reported(*block, *run, true)? {
                    return Ok(());
                }
                self.reports_on(*block, *run)?;
                self.edit_run(*block, |run| run.state = RunState::Lost)
            }
            Op::RunSaved { block, run, digest } => {
                self.reports_on(*block, *run)?;
                let saved = digest.map(|digest| Delta::PutSaved(*block, digest));
                self.beside.push(saved.unwrap_or(Delta::DropSaved(*block)));
                Ok(())
            }
            Op::Withdraw { block, why } => self.withdraw(*block, why),
            _ => Ok(()),
        }
    }

    pub(super) const fn new_run(
        &self,
        id: RunId,
        generation: CreatorGeneration,
        state: RunState,
    ) -> Run {
        Run {
            id,
            server: self.given.server,
            generation,
            state,
            started: self.now,
            ended: None,
            outcome: None,
            proc: None,
        }
    }

    fn edit_run(&mut self, key: BlockKey, edit: impl FnOnce(&mut Run)) -> Result<(), Refusal> {
        let none = Refusal::Stale { current: None };
        let mut block = self.block_mut(key)?;
        edit(block.run.as_mut().ok_or(none)?);
        Ok(())
    }

    /// Put a new run on a block and keep the one it replaces.
    fn begin(&mut self, key: BlockKey, run: Run) -> Result<(), Refusal> {
        let old = self.block_mut(key)?.run.replace(run.into());
        self.past.extend(old.map(|old| (key, old)));
        Ok(())
    }

    /// The number a block's next run gets. It never repeats, not even across
    /// a time the block was gone.
    fn next_run(&self, block: &Block) -> RunId {
        let external = block.external.as_ref();
        let external = external.and_then(|id| self.model.external(&block.made_by.creator, id));
        let gone = external.and_then(|external| external.last_run);
        let last = block.run.as_ref().map(|run| run.id).max(gone);
        let last = last.max(self.last_stop(block.key));
        last.map_or(RunId::FIRST, RunId::next)
    }

    fn stop_run(&mut self, key: BlockKey, run: RunId, force: bool) -> Result<(), Refusal> {
        self.may(Verb::Terminate, Record::Block(key))?;
        let state = self.current(key, run)?.state;
        self.effects.extend(self.stop(self.block(key)?, force));
        // A lost run stays lost until someone knows it ended.
        if matches!(state, RunState::Starting | RunState::Running) {
            self.edit_run(key, |run| run.state = RunState::Stopping)?;
        }
        Ok(())
    }

    /// The block's run, if it is `run` and may still be running.
    fn current(&self, key: BlockKey, run: RunId) -> Result<&Run, Refusal> {
        let current = self.block(key)?.run.as_deref();
        let stale = Refusal::Stale {
            current: current.map(|run| run.id),
        };
        current
            .filter(|current| current.id == run && current.state.may_be_running())
            .ok_or(stale)
    }

    fn run_again(&mut self, key: BlockKey, expected: Revision) -> Result<(), Refusal> {
        let block = self.block(key)?;
        self.understood(&Record::Block(key))?;
        self.may(Verb::Create, Record::Block(key))?;
        if block.revision != expected {
            let current = block.revision;
            return Err(Refusal::Conflict { current });
        }
        if block.run.is_none() && may_be_running(block) {
            return Err(Refusal::Uncertain(key));
        }
        match block.run.as_ref().map(|run| run.state) {
            Some(RunState::Lost) => return Err(Refusal::Uncertain(key)),
            Some(state) if state.may_be_running() => return Err(Refusal::StillRunning(key)),
            Some(_) if !block.facts.can_run_again => return Err(Refusal::OnlyOnce(key)),
            // Over, or saved for later and never started.
            None | Some(_) => {}
        }
        self.not_closing(CloseTarget::Block(key))?;
        let generation = match block.home {
            Home::Here => self.generation(&block.made_by.creator)?,
            Home::On(_) => CreatorGeneration::ZERO,
            Home::Unmatched { .. } => {
                return Err(Refusal::Invalid("its host is not known"));
            }
        };
        let run = self.new_run(self.next_run(block), generation, RunState::Starting);
        self.effects.push(Effect::Start {
            block: self.reference(block),
            run: run.id,
            generation,
        });
        self.begin(key, run)
    }

    // ---- reports -------------------------------------------------------------

    /// The run a report ends or loses. A creator must be the registration
    /// that holds it.
    fn reports_on(&self, key: BlockKey, run: RunId) -> Result<(), Refusal> {
        self.speaks_for(self.block(key)?)?;
        let held = self.current(key, run)?;
        let caller = self
            .caller
            .creator
            .as_ref()
            .filter(|_| !self.caller.is_server());
        if caller.is_some_and(|caller| caller.generation != held.generation) {
            return Err(Refusal::NotTheOwner);
        }
        Ok(())
    }

    /// Refuse if a live registration of a creator of this host, other than
    /// `claimed`, has a run. A lost one is nobody's.
    pub(super) fn not_held(
        &self,
        block: BlockKey,
        creator: &CreatorName,
        run: &Run,
        claimed: CreatorGeneration,
    ) -> Result<(), Refusal> {
        let generation = run.generation;
        let live = self.given.creators.get(creator);
        let held = run.state.may_be_running() && run.state != RunState::Lost;
        if held && generation != claimed && live.is_some_and(|live| live.contains(&generation)) {
            return Err(Refusal::HeldElsewhere { block, generation });
        }
        Ok(())
    }

    /// [`Self::not_held`] for the calling creator. The server speaks for all.
    fn not_held_by_other(
        &self,
        block: BlockKey,
        creator: &CreatorName,
        run: &Run,
    ) -> Result<(), Refusal> {
        let caller = self.caller.creator.as_ref();
        let caller = caller.filter(|_| !self.caller.is_server());
        caller.map_or(Ok(()), |caller| {
            self.not_held(block, creator, run, caller.generation)
        })
    }

    /// Refuse a registration the caller does not hold, one that is not the
    /// one that has the run while that is live, or an older one than
    /// the run already belongs to.
    fn holds(&self, block: &Block, generation: CreatorGeneration) -> Result<(), Refusal> {
        self.speaks_for(block)?;
        let caller = self
            .caller
            .creator
            .as_ref()
            .filter(|_| !self.caller.is_server());
        if let Some(run) = block.run.as_ref().filter(|_| block.home == Home::Here) {
            self.not_held(block.key, &block.made_by.creator, run, generation)?;
        }
        let run = block.run.as_ref().map(|run| run.generation);
        let other = caller.is_some_and(|caller| caller.generation != generation);
        if other || run.is_some_and(|run| generation < run) {
            return Err(Refusal::NotTheOwner);
        }
        Ok(())
    }

    /// Ask another registration for a start nobody confirmed.
    fn start_again(
        &mut self,
        key: BlockKey,
        id: RunId,
        generation: CreatorGeneration,
    ) -> Result<(), Refusal> {
        let block = self.block(key)?;
        if block.home != Home::Here {
            return Err(Refusal::Invalid("its own host asks for its starts"));
        }
        let run = self.current(key, id)?;
        if run.state != RunState::Starting {
            let current = Some(run.id);
            return Err(Refusal::Stale { current });
        }
        // The server that was asked may have started it and gone before it
        // could say so. A second one would then run beside the first.
        if block.facts.ends_with == EndsWith::Server {
            return Err(Refusal::Uncertain(key));
        }
        let creator = &block.made_by.creator;
        self.not_held(key, creator, run, generation)?;
        if generation <= run.generation {
            return Err(Refusal::NotTheOwner);
        }
        let live = self.given.creators.get(creator);
        if !live.is_some_and(|live| live.contains(&generation)) {
            return Err(Refusal::CreatorAway(creator.clone()));
        }
        let start = Effect::Start {
            block: self.reference(block),
            run: id,
            generation,
        };
        let server = self.given.server;
        self.edit_run(key, |run| {
            run.generation = generation;
            run.server = server;
        })?;
        self.effects.push(start);
        Ok(())
    }

    /// A run started. Either the one phux asked for, or a new one its creator
    /// started by itself on a block it kept, once the last was over.
    fn run_started(
        &mut self,
        key: BlockKey,
        id: RunId,
        generation: CreatorGeneration,
        proc: Option<ProcIdentity>,
    ) -> Result<(), Refusal> {
        if self.stop_again(key, id, generation, proc)? {
            return Ok(());
        }
        let block = self.block(key)?;
        self.holds(block, generation)?;
        // Its number may mean another block by now, so nothing said about it
        // can be about this one.
        if matches!(block.home, Home::Unmatched { .. }) {
            return Err(Refusal::Invalid("its host is not known"));
        }
        let run = block.run.as_deref();
        let current = run.map(|run| run.id);
        let not_it = Refusal::Stale { current };
        let state = run.filter(|run| run.id == id).map(|run| run.state);
        match state {
            Some(RunState::Starting) => {}
            // Said again, or said after it was asked to stop. It may add the
            // process, and nothing it said before is taken back.
            Some(RunState::Running | RunState::Stopping) => {
                if run.is_some_and(|run| run.generation != generation) {
                    return Err(not_it);
                }
            }
            _ => {
                let over = run.is_none_or(|run| !run.state.may_be_running());
                // Another host numbers its own runs, and may be further on
                // than the one this host asked it for.
                let (next, over) = match block.home {
                    Home::Here => (self.caller.made(block) && id == self.next_run(block), over),
                    _ => (
                        current.is_none_or(|current| id > current),
                        over || run.is_some_and(|run| run.state == RunState::Starting),
                    ),
                };
                if !over || !next {
                    return Err(not_it);
                }
                self.begin(key, self.new_run(id, generation, RunState::Starting))?;
            }
        }
        let server = self.given.server;
        self.edit_run(key, |run| {
            if run.state == RunState::Starting {
                run.state = RunState::Running;
            }
            run.generation = generation;
            run.server = server;
            if run.proc.is_none() {
                run.proc = proc.map(Into::into);
            }
        })
    }

    /// A creator that came back still has a run, whatever phux last heard of
    /// it. One that was asked to stop is still stopping.
    fn run_resumed(
        &mut self,
        key: BlockKey,
        id: RunId,
        generation: CreatorGeneration,
        proc: Option<ProcIdentity>,
    ) -> Result<(), Refusal> {
        if self.stop_again(key, id, generation, proc)? {
            return Ok(());
        }
        self.holds(self.block(key)?, generation)?;
        self.current(key, id)?;
        self.take_back(key, generation)?;
        if let Some(proc) = proc {
            self.edit_run(key, |run| run.proc = Some(proc.into()))?;
        }
        Ok(())
    }

    /// Give a block's run to a registration of its creator, or start its next
    /// run if the last is over: the creator says it is running.
    pub(super) fn take_back(
        &mut self,
        key: BlockKey,
        generation: CreatorGeneration,
    ) -> Result<(), Refusal> {
        let block = self.block(key)?;
        self.holds(block, generation)?;
        let live = block
            .run
            .as_ref()
            .is_some_and(|run| run.state.may_be_running());
        if !live {
            let run = self.new_run(self.next_run(block), generation, RunState::Running);
            return self.begin(key, run);
        }
        let server = self.given.server;
        self.edit_run(key, |run| {
            run.generation = generation;
            run.server = server;
            if run.state != RunState::Stopping {
                run.state = RunState::Running;
            }
        })
    }

    /// A run ended. Its block goes too unless it is kept, or how it ended is
    /// worth reading: it never started, or nobody saw.
    fn run_ended(&mut self, key: BlockKey, id: RunId, outcome: &Outcome) -> Result<(), Refusal> {
        if self.stop_reported(key, id, false)? {
            return Ok(());
        }
        self.reports_on(key, id)?;
        let now = self.now;
        self.edit_run(key, |run| {
            run.state = outcome.ends_in();
            run.ended = Some(now);
            run.outcome = Some(outcome.clone().into());
        })?;
        let seen = !matches!(outcome, Outcome::NotStarted { .. } | Outcome::Unobserved);
        if !seen || self.block(key)?.on_end == OnEnd::Keep {
            // It exited, so whoever ran it was done. A signal, or an end
            // nobody saw, is something to recover from.
            let done = matches!(outcome, Outcome::Exited { .. });
            self.beside.extend(done.then_some(Delta::DropSaved(key)));
            return Ok(());
        }
        self.drop_with_bound(key, Gone::Ended)
    }

    /// Remove a block that is over, and end what is bound to it.
    fn drop_with_bound(&mut self, key: BlockKey, why: Gone) -> Result<(), Refusal> {
        let all = self.model.with_bound(key);
        self.take_out_all(&all)?;
        for bound in all {
            if bound == key {
                self.drop_block(key, why)?;
                continue;
            }
            let block = self.block(bound)?.clone();
            // What already lived elsewhere is not ended with something here.
            if only_unshown(&block, CloseTarget::Block(key)) {
                self.drop_block(bound, Gone::Unshown)?;
                continue;
            }
            self.end(&block, block.bound_to, false, self.operation);
            self.drop_block(bound, Gone::Ended)?;
        }
        Ok(())
    }

    /// A run with its end, unless it had one.
    fn over(&self, mut run: Kept<Run>, outcome: &Open<Outcome>) -> Kept<Run> {
        if run.state.may_be_running() {
            run.state = outcome.known().map_or(RunState::Ended, Outcome::ends_in);
            run.ended = Some(self.now);
            run.outcome = Some(outcome.clone());
        }
        run
    }

    /// A creator takes its block back, and says why. Even if it only ended,
    /// nothing is stopped but what is bound to it.
    fn withdraw(&mut self, key: BlockKey, why: &Withdrawn) -> Result<(), Refusal> {
        let name = self.caller.creator.as_ref().map(|creator| &creator.name);
        let theirs = |creator: &CreatorName| self.caller.is_server() || Some(creator) == name;
        if let Some(block) = self.model.block(key) {
            self.speaks_for(block)?;
            if let Some(run) = &block.run {
                self.not_held_by_other(key, &block.made_by.creator, run)?;
            }
        } else {
            let mut known = self.model.claims_on(key);
            if !known.any(|(creator, _)| theirs(&creator)) {
                return Err(Refusal::NotFound(Record::Block(key)));
            }
        }
        let stops = self.model.stops_of(key);
        let theirs: Vec<_> = stops.filter(|stop| theirs(&stop.creator)).collect();
        for stop in &theirs {
            self.not_held_by_other(key, &stop.creator, &stop.run)?;
        }
        let stops: Vec<_> = theirs.iter().map(|stop| (key, stop.run.id)).collect();
        for stop in stops {
            self.drop_stop(stop);
        }
        if let Some(block) = self.model.block(key) {
            let gone = if let Withdrawn::Ended { outcome } = why {
                let over = block.run.clone().map(|run| self.over(run, outcome));
                self.past.extend(over.map(|run| (key, run)));
                Gone::Ended
            } else {
                Gone::Withdrawn
            };
            self.drop_with_bound(key, gone)?;
        }
        if *why == Withdrawn::NotShared {
            self.forget_name(key);
        }
        Ok(())
    }
}
