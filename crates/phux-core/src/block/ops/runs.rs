//! Starting, stopping, and what creators report about their runs.

use super::answer::{Delta, Effect, Event, Gone, Refusal};
use super::close::{may_be_running, only_unshown};
use super::work::Work;
use crate::activation::ProcIdentity;
use crate::actor::Verb;
use crate::block::names::CreatorName;
use crate::block::open::{Kept, Open};
use crate::block::record::{Block, Home, OnEnd};
use crate::block::request::{Op, Withdrawn};
use crate::block::rule::Record;
use crate::block::run::{CloseTarget, Outcome, Run, RunState, StopBy};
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
                self.run_again(*block, *expected)?;
                if let Some(digest) = options_digest {
                    self.may_open_like(*block)?;
                    self.beside.push(Delta::PutOptions(*block, *digest));
                }
                Ok(())
            }
            Op::StartAgain {
                block,
                run,
                generation,
            } => self.start_again(*block, *run, *generation),
            Op::HandOver {
                block,
                run,
                generation,
            } => self.hand_over(*block, *run, *generation),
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
                why,
            } => self.run_ended(*block, *run, outcome, why.as_deref()),
            Op::RunLost { block, run } => {
                if self.stop_reported(*block, *run, true)? {
                    return Ok(());
                }
                self.reports_on(*block, *run)?;
                self.edit_run(*block, |run| run.state = RunState::Lost)?;
                self.stop_what_was_found(*block)
            }
            Op::RunSaved { block, run, digest } => {
                self.reports_on(*block, *run)?;
                let saved = digest.map(|digest| Delta::PutSaved(*block, digest));
                self.beside.push(saved.unwrap_or(Delta::DropSaved(*block)));
                Ok(())
            }
            Op::ForgetIds { at_most } => {
                self.forget_ids(*at_most);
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
            stop: None,
            why: None,
        }
    }

    pub(super) fn edit_run(
        &mut self,
        key: BlockKey,
        edit: impl FnOnce(&mut Run),
    ) -> Result<(), Refusal> {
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
        let current = self.current(key, run)?;
        let force = force || current.killed_at_once();
        let by = if force {
            StopBy::Force.into()
        } else {
            let before = current.stop.clone();
            before.unwrap_or_else(|| StopBy::Asking.into())
        };
        self.effects.extend(self.stop(self.block(key)?, force));
        // A lost run stays lost until someone knows it ended.
        self.edit_run(key, |run| {
            run.stop = Some(by);
            if matches!(run.state, RunState::Starting | RunState::Running) {
                run.state = RunState::Stopping;
            }
        })?;
        Ok(())
    }

    /// The block's run, if it is `run` and may still be running.
    pub(super) fn current(&self, key: BlockKey, run: RunId) -> Result<&Run, Refusal> {
        let current = self.block(key)?.run.as_deref();
        let stale = Refusal::Stale {
            current: current.map(|run| run.id),
        };
        current
            .filter(|current| current.id == run && current.state.may_be_running())
            .ok_or(stale)
    }

    /// Refuse who could not open a block in the place of this one. Other options
    /// make it another one.
    fn may_open_like(&self, key: BlockKey) -> Result<(), Refusal> {
        let block = self.block(key)?;
        self.may(Verb::Create, Record::Session(block.session))?;
        match block.home {
            Home::On(host) => self.may(Verb::Create, Record::OtherHost(host)),
            Home::Here | Home::Unmatched { .. } => Ok(()),
        }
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

    /// [`Self::not_held`] for the calling creator. The server speaks for all.
    fn not_held_by_other(
        &self,
        block: BlockKey,
        creator: &CreatorName,
        run: &Run,
    ) -> Result<(), Refusal> {
        let caller = self.caller.creator.as_ref();
        let Some(caller) = caller.filter(|_| !self.caller.is_server()) else {
            return Ok(());
        };
        self.not_held(block, creator, run, caller.generation)?;
        if run.state.may_be_running() && caller.generation < run.generation {
            return Err(Refusal::NotTheOwner);
        }
        Ok(())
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
        self.take_back(key, generation, proc)
    }

    /// Give a block's run to a registration of its creator, or start its next
    /// run if the last is over: the creator says it is running.
    pub(super) fn take_back(
        &mut self,
        key: BlockKey,
        generation: CreatorGeneration,
        proc: Option<ProcIdentity>,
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
                run.state = if run.stop.is_some() {
                    RunState::Stopping
                } else {
                    RunState::Running
                };
            }
            if let Some(proc) = proc {
                run.proc = Some(proc.into());
            }
        })?;
        self.ask_again_to_stop(key)
    }

    /// A run ended. Its block goes too unless it is kept, or how it ended is
    /// worth reading: it never started, or nobody saw and it is missed.
    fn run_ended(
        &mut self,
        key: BlockKey,
        id: RunId,
        outcome: &Outcome,
        why: Option<&str>,
    ) -> Result<(), Refusal> {
        if self.stop_reported(key, id, false)? {
            self.say_ended(key, id, outcome.ends_in(), Some(&outcome.clone().into()));
            return Ok(());
        }
        self.reports_on(key, id)?;
        let now = self.now;
        self.edit_run(key, |run| {
            run.state = outcome.ends_in();
            run.ended = Some(now);
            run.outcome = Some(outcome.clone().into());
            run.why = why.map(str::to_owned);
        })?;
        let block = self.block(key)?;
        let stays = match outcome {
            Outcome::NotStarted { .. } => true,
            Outcome::Unobserved => block.facts.is_missed(),
            _ => false,
        };
        if stays || block.on_end == OnEnd::Keep {
            // It exited, so whoever ran it was done. A signal, or an end
            // nobody saw, is something to recover from.
            let done = matches!(outcome, Outcome::Exited { .. });
            self.beside.extend(done.then_some(Delta::DropSaved(key)));
            return Ok(());
        }
        self.say_ended(key, id, outcome.ends_in(), Some(&outcome.clone().into()));
        self.drop_with_bound(key, Gone::Ended)
    }

    /// Say how a run ended whose block can't show it any more.
    fn say_ended(
        &mut self,
        block: BlockKey,
        run: RunId,
        state: RunState,
        how: Option<&Open<Outcome>>,
    ) {
        self.ended.push(Event::RunChanged {
            block,
            run,
            state,
            outcome: how.cloned(),
        });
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
        let (server, name) = (self.caller.is_server(), self.caller.creator.as_ref());
        let name = name.map(|creator| creator.name.clone());
        let theirs = |creator: &CreatorName| server || Some(creator) == name.as_ref();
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
        let own: Vec<_> = stops.filter(|stop| theirs(&stop.creator)).collect();
        for stop in &own {
            self.not_held_by_other(key, &stop.creator, &stop.run)?;
        }
        let stops: Vec<_> = own.iter().map(|stop| (key, stop.run.id)).collect();
        for (key, run) in stops {
            self.drop_stop((key, run));
            if let Withdrawn::Ended { outcome } = why {
                let state = outcome.known().map_or(RunState::Ended, Outcome::ends_in);
                self.say_ended(key, run, state, Some(outcome));
            }
        }
        if let Some(block) = self.model.block(key) {
            let gone = if let Withdrawn::Ended { outcome } = why {
                let was = block.run.as_ref().map(|run| run.state);
                let over = block.run.clone().map(|run| self.over(run, outcome));
                if let Some(run) = over {
                    if was.is_some_and(RunState::may_be_running) {
                        self.say_ended(key, run.id, run.state, Some(outcome));
                    }
                    self.past.push((key, run));
                }
                Gone::Ended
            } else {
                Gone::Withdrawn
            };
            self.drop_with_bound(key, gone)?;
        }
        if *why == Withdrawn::NotShared {
            self.forget_name(key);
            self.mark_unshared(key, |creator| server || Some(creator) == name.as_ref());
        }
        Ok(())
    }
}
