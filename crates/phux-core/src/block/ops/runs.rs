//! Starting, stopping, and what creators report about their runs.

use super::answer::{Effect, Gone, Refusal};
use super::work::Work;
use crate::activation::ProcIdentity;
use crate::actor::Verb;
use crate::block::record::{Block, Home, OnEnd};
use crate::block::request::Op;
use crate::block::rule::Record;
use crate::block::run::{CloseTarget, Outcome, Run, RunState};
use crate::keys::{BlockKey, CreatorGeneration, Revision, RunId};

impl Work<'_> {
    pub(super) fn run_op(&mut self, op: &Op) -> Result<(), Refusal> {
        match op {
            Op::StopRun { block, run, force } => self.stop_run(*block, *run, *force),
            Op::RunAgain {
                block, expected, ..
            } => self.run_again(*block, *expected),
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
                self.reports_on(*block, *run)?;
                self.run_mut(*block)?.state = RunState::Lost;
                Ok(())
            }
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

    fn run_mut(&mut self, key: BlockKey) -> Result<&mut Run, Refusal> {
        let none = Refusal::Stale { current: None };
        let run = self.block_mut(key)?.run.as_mut().ok_or(none)?;
        Ok(&mut run.known)
    }

    /// Put a new run on a block and keep the one it replaces.
    fn begin(&mut self, key: BlockKey, run: Run) -> Result<(), Refusal> {
        let old = self.block_mut(key)?.run.replace(run.into());
        self.past.extend(old.map(|old| (key, old.known)));
        Ok(())
    }

    /// The number a block's next run gets. It never repeats, not even across
    /// a time the block was gone.
    fn next_run(&self, block: &Block) -> RunId {
        let external = block.external.as_ref();
        let external = external.and_then(|id| self.model.external(&block.made_by.creator, id));
        let gone = external.and_then(|external| external.last_run);
        let last = block.run.as_ref().map(|run| run.id).max(gone);
        last.map_or(RunId::FIRST, RunId::next)
    }

    /// The effect that stops a block's run, if it may be running.
    pub(super) fn stop(&self, block: &Block, force: bool) -> Option<Effect> {
        let run = block.run.as_ref()?;
        let reachable = !matches!(block.home, Home::Unmatched { .. });
        (reachable && run.state.may_be_running()).then(|| Effect::Stop {
            block: self.reference(block),
            creator: block.made_by.creator.clone(),
            run: run.id,
            generation: run.generation,
            proc: run.proc.as_ref().map(|proc| proc.known),
            force,
        })
    }

    fn stop_run(&mut self, key: BlockKey, run: RunId, force: bool) -> Result<(), Refusal> {
        self.may(Verb::Terminate, Record::Block(key))?;
        let state = self.current(key, run)?.state;
        self.effects.extend(self.stop(self.block(key)?, force));
        // A lost run stays lost until someone knows it ended.
        if matches!(state, RunState::Starting | RunState::Running) {
            self.run_mut(key)?.state = RunState::Stopping;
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
        match block.run.as_ref().map(|run| run.state) {
            Some(RunState::Lost) => return Err(Refusal::Uncertain(key)),
            Some(state) if state.may_be_running() => return Err(Refusal::StillRunning(key)),
            Some(_) if !block.facts.can_run_again => return Err(Refusal::OnlyOnce(key)),
            // Over, or saved for later and never started.
            None | Some(_) => {}
        }
        self.not_closing(CloseTarget::Block(key))?;
        let generation = match block.home {
            Home::Here => {
                let creator = &block.made_by.creator;
                let generation = self.given.creators.get(creator).copied();
                generation.ok_or_else(|| Refusal::CreatorAway(creator.clone()))?
            }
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

    /// Refuse a registration the caller does not hold, or an older one than
    /// the run already belongs to.
    fn holds(&self, block: &Block, generation: CreatorGeneration) -> Result<(), Refusal> {
        self.speaks_for(block)?;
        let caller = self
            .caller
            .creator
            .as_ref()
            .filter(|_| !self.caller.is_server());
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
        let block = self.block(key)?;
        self.holds(block, generation)?;
        let run = block.run.as_deref();
        let current = run.map(|run| run.id);
        let asked = run.is_some_and(|run| {
            run.id == id && matches!(run.state, RunState::Starting | RunState::Stopping)
        });
        if !asked {
            let over = run.is_none_or(|run| !run.state.may_be_running());
            // Another host numbers its own runs, and may be further on.
            let next = match block.home {
                Home::Here => self.caller.made(block) && id == self.next_run(block),
                _ => current.is_none_or(|current| id > current),
            };
            if !over || !next {
                return Err(Refusal::Stale { current });
            }
            self.begin(key, self.new_run(id, generation, RunState::Starting))?;
        }
        let run = self.run_mut(key)?;
        if run.state == RunState::Starting {
            run.state = RunState::Running;
        }
        run.generation = generation;
        if let Some(proc) = proc {
            run.proc = Some(proc.into());
        }
        Ok(())
    }

    /// A creator that came back still has a run. One that was asked to stop
    /// is still stopping.
    fn run_resumed(
        &mut self,
        key: BlockKey,
        id: RunId,
        generation: CreatorGeneration,
        proc: Option<ProcIdentity>,
    ) -> Result<(), Refusal> {
        self.holds(self.block(key)?, generation)?;
        let state = self.current(key, id)?.state;
        if state == RunState::Starting {
            return Err(Refusal::Stale { current: Some(id) });
        }
        self.take_back(key, generation)?;
        if let Some(proc) = proc {
            self.run_mut(key)?.proc = Some(proc.into());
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
        let run = self.run_mut(key)?;
        run.generation = generation;
        run.server = server;
        if run.state != RunState::Stopping {
            run.state = RunState::Running;
        }
        Ok(())
    }

    /// A run ended. Its block goes too unless it is kept, or how it ended is
    /// worth reading: it never started, or nobody saw.
    fn run_ended(&mut self, key: BlockKey, id: RunId, outcome: &Outcome) -> Result<(), Refusal> {
        self.reports_on(key, id)?;
        let now = self.now;
        let run = self.run_mut(key)?;
        run.state = outcome.ends_in();
        run.ended = Some(now);
        run.outcome = Some(outcome.clone().into());
        let seen = !matches!(outcome, Outcome::NotStarted { .. } | Outcome::Unobserved);
        if !seen || self.block(key)?.on_end == OnEnd::Keep {
            return Ok(());
        }
        for key in self.model.with_bound(key) {
            let block = self.block(key)?;
            self.effects.extend(self.stop(block, false));
            self.drop_block(key, Gone::Ended)?;
        }
        Ok(())
    }
}
