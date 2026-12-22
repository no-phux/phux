//! What became of each run while no server was there to see.

use crate::activation::ProcIdentity;
use crate::block::facts::EndsWith;
use crate::block::model::Model;
use crate::block::names::CreatorName;
use crate::block::record::{Block, Home};
use crate::block::run::{Run, RunState};
use crate::keys::{BlockKey, InstanceId, RunId};

/// What a restarted server does about a run an earlier one left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    /// Nothing. It lives elsewhere, and whoever has it will say: its creator
    /// when it returns, or its host.
    Stays,
    /// Look for its process. If it is gone the run ended unobserved; if it
    /// may be there the run is lost.
    Ask(ProcIdentity),
    /// It lived in the old server and ended with it: report it as
    /// [`crate::block::Outcome::Unobserved`].
    Ended,
    /// It may have started and nobody knows its process: report it as lost.
    Lost,
}

impl Model {
    /// Every run that may be going and that `server` did not start or take
    /// over, with what to do about it. A run whose handle was handed over by
    /// a live upgrade is the caller's to skip.
    pub fn after_restart(
        &self,
        server: InstanceId,
    ) -> impl Iterator<Item = (BlockKey, RunId, Fate)> {
        let runs = self
            .blocks()
            .filter_map(|block| Some((block, block.run.as_deref()?)));
        runs.filter(move |(_, run)| run.server != server && run.state.may_be_running())
            .map(|(block, run)| (block.key, run.id, fate(block, run)))
    }

    /// Every run that ended because its creator's program did. A creator
    /// that is only disconnected has not.
    pub fn ended_with(&self, creator: &CreatorName) -> impl Iterator<Item = (BlockKey, RunId)> {
        let made = self.blocks().filter(move |block| {
            block.made_by.creator == *creator
                && block.home == Home::Here
                && block.facts.ends_with == EndsWith::Creator
        });
        made.filter_map(|block| {
            let run = block.run.as_ref()?;
            run.state.may_be_running().then_some((block.key, run.id))
        })
    }
}

fn fate(block: &Block, run: &Run) -> Fate {
    if block.home != Home::Here || block.facts.ends_with != EndsWith::Server {
        return Fate::Stays;
    }
    match (&run.proc, run.state) {
        (Some(proc), _) => Fate::Ask(proc.known),
        (None, RunState::Lost) => Fate::Stays,
        // Started, or not: the word that would have said so may be what the
        // crash took.
        (None, RunState::Starting) => Fate::Lost,
        (None, _) => Fate::Ended,
    }
}
