//! Which registration of its creator has a run, and how the server gives it to
//! another.

use super::answer::{Effect, Refusal};
use super::work::Work;
use crate::block::facts::EndsWith;
use crate::block::names::CreatorName;
use crate::block::record::Home;
use crate::block::run::{Run, RunState};
use crate::keys::{BlockKey, CreatorGeneration, RunId};

impl Work<'_> {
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

    /// Refuse a registration that is not newer than the one a run has had, or
    /// that is not here.
    fn may_follow(
        &self,
        creator: &CreatorName,
        run: &Run,
        generation: CreatorGeneration,
    ) -> Result<(), Refusal> {
        if generation <= run.generation {
            return Err(Refusal::NotTheOwner);
        }
        let live = self.given.creators.get(creator);
        if !live.is_some_and(|live| live.contains(&generation)) {
            return Err(Refusal::CreatorAway(creator.clone()));
        }
        Ok(())
    }

    /// Ask another registration for a start nobody confirmed.
    pub(super) fn start_again(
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
        self.may_follow(creator, run, generation)?;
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

    /// Give a run to a registration that proved it is its own, whoever has it
    /// now. What waits to stop is asked of the new one again.
    pub(super) fn hand_over(
        &mut self,
        key: BlockKey,
        id: RunId,
        generation: CreatorGeneration,
    ) -> Result<(), Refusal> {
        let server = self.given.server;
        if let Some(stop) = self.model.stops.get(&(key, id)) {
            self.may_follow(&stop.creator, &stop.run, generation)?;
            let mut stop = (**stop).clone();
            stop.run.generation = generation;
            stop.run.server = server;
            self.effects.push(stop.effect(self.model.host));
            self.write(stop);
            return Ok(());
        }
        let block = self.block(key)?;
        if block.home != Home::Here {
            return Err(Refusal::Invalid("its own host knows who has it"));
        }
        let run = self.current(key, id)?;
        if run.state == RunState::Starting {
            return Err(Refusal::Invalid("it is starting; ask for that again"));
        }
        self.may_follow(&block.made_by.creator, run, generation)?;
        self.edit_run(key, |run| {
            run.generation = generation;
            run.server = server;
        })
    }
}
