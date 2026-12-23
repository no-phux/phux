//! Stopping runs, and remembering the ones whose block is already gone.

use super::answer::{Effect, Refusal};
use super::work::Work;
use crate::activation::ProcIdentity;
use crate::block::facts::EndsWith;
use crate::block::ids::{BlockRef, HostKey};
use crate::block::open::Extra;
use crate::block::record::{Block, Home};
use crate::block::run::{PendingStop, Run, RunState};
use crate::keys::{BlockKey, CreatorGeneration, OperationId, RunId};

impl PendingStop {
    /// What delivers it, on the host whose record it is. Deliver it again
    /// whenever its creator registers and after every start of the server:
    /// stopping twice does no harm.
    #[must_use]
    pub fn effect(&self, host: HostKey) -> Effect {
        Effect::Stop {
            block: BlockRef {
                host,
                block: self.block,
            },
            creator: self.creator.clone(),
            run: self.run.id,
            generation: self.run.generation,
            proc: self.run.proc.as_ref().map(|proc| proc.known),
            force: self.force,
        }
    }
}

impl Work<'_> {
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

    /// Whoever has a run now is asked to stop it, if someone wanted that: the
    /// one before may never have heard.
    pub(super) fn ask_again_to_stop(&mut self, key: BlockKey) -> Result<(), Refusal> {
        let block = self.block(key)?;
        let run = block.run.as_ref();
        if run.is_some_and(|run| run.state == RunState::Stopping) {
            let force = run.is_some_and(|run| run.killed_at_once());
            self.effects.extend(self.stop(block, force));
        }
        Ok(())
    }

    /// A server found a program of the one before it that was to be stopped.
    /// Nobody resumes what the server itself runs, so it is asked now.
    pub(super) fn stop_what_was_found(&mut self, key: BlockKey) -> Result<(), Refusal> {
        let block = self.block(key)?;
        let found = |run: &Run| run.proc.is_some() && run.stop.is_some();
        let run = block.run.as_ref().filter(|run| found(run));
        if let Some(run) = run.filter(|_| block.facts.ends_with == EndsWith::Server) {
            self.effects.extend(self.stop(block, run.killed_at_once()));
        }
        Ok(())
    }

    /// Stop the run of a block of this host whose record is about to go, and
    /// keep that as owed until someone says it ended: after a crash nothing
    /// else would know there is a program to look for.
    pub(super) fn stop_for_good(
        &mut self,
        block: &Block,
        bound_to: Option<BlockKey>,
        force: bool,
        close: OperationId,
    ) {
        let Some(run) = block.run.clone().filter(|run| run.state.may_be_running()) else {
            return;
        };
        let force = force || run.killed_at_once();
        let stop = PendingStop {
            block: block.key,
            creator: block.made_by.creator.clone(),
            run,
            ends_with: block.facts.ends_with,
            bound_to,
            close,
            since: self.now,
            force,
            extra: Extra::new(),
        };
        self.effects.push(stop.effect(self.model.host));
        self.write(stop);
    }

    /// The last run a key had whose end nobody has confirmed.
    pub(super) fn last_stop(&self, key: BlockKey) -> Option<RunId> {
        self.model.stops_of(key).map(|stop| stop.run.id).last()
    }

    /// The stop pending for a run whose block is gone, if the caller may
    /// report about it.
    fn pending(
        &self,
        key: BlockKey,
        run: RunId,
        generation: Option<CreatorGeneration>,
    ) -> Result<Option<&PendingStop>, Refusal> {
        let Some(stop) = self.model.stops.get(&(key, run)) else {
            return Ok(None);
        };
        if let Some(claimed) = generation {
            self.not_held(key, &stop.creator, &stop.run, claimed)?;
            if claimed < stop.run.generation {
                return Err(Refusal::NotTheOwner);
            }
        }
        if self.caller.is_server() {
            return Ok(Some(stop));
        }
        let caller = self.caller.creator.as_ref();
        let caller = caller.filter(|caller| caller.name == stop.creator);
        let held = generation.unwrap_or(stop.run.generation);
        let theirs = caller.is_some_and(|caller| caller.generation == held);
        if theirs && held >= stop.run.generation {
            return Ok(Some(stop));
        }
        Err(Refusal::NotTheOwner)
    }

    /// Whether a report that a run is over was about one whose block is gone.
    /// That settles it. So does word that nobody holds it (`lost`), unless its
    /// process is known: then there is still something to end.
    pub(super) fn stop_reported(
        &mut self,
        key: BlockKey,
        run: RunId,
        lost: bool,
    ) -> Result<bool, Refusal> {
        let Some(stop) = self.pending(key, run, None)? else {
            return Ok(false);
        };
        if !lost || stop.run.proc.is_none() {
            self.drop_stop((key, run));
        }
        Ok(true)
    }

    /// Whether a report that a run is going was about one whose block is
    /// gone. Its creator is then told again to stop it.
    pub(super) fn stop_again(
        &mut self,
        key: BlockKey,
        run: RunId,
        generation: CreatorGeneration,
        proc: Option<ProcIdentity>,
    ) -> Result<bool, Refusal> {
        let Some(stop) = self.pending(key, run, Some(generation))? else {
            return Ok(false);
        };
        let mut stop = stop.clone();
        stop.run.generation = generation;
        stop.run.server = self.given.server;
        stop.run.state = RunState::Stopping;
        if let Some(proc) = proc {
            stop.run.proc = Some(proc.into());
        }
        self.effects.push(stop.effect(self.model.host));
        self.write(stop);
        Ok(true)
    }
}
