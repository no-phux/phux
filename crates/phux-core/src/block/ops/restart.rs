//! What became of each run while no server was there to see.

use crate::activation::ProcIdentity;
use crate::block::facts::EndsWith;
use crate::block::model::Model;
use crate::block::names::CreatorName;
use crate::block::record::Home;
use crate::block::run::{Run, RunState};
use crate::keys::{BlockKey, InstanceId, RunId};

/// What a restarted server does about a run an earlier one left.
///
/// For a run whose block is gone ([`crate::block::PendingStop`]), "may be
/// there" means stop it again, not lose it.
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
    /// over, with what to do about it, those whose block is gone included. A
    /// run whose handle was handed over by a live upgrade is the caller's to
    /// skip.
    pub fn after_restart(
        &self,
        server: InstanceId,
    ) -> impl Iterator<Item = (BlockKey, RunId, Fate)> {
        self.open_runs()
            .filter(move |open| open.run.server != server)
            .map(|open| (open.block, open.run.id, fate(&open)))
    }

    /// Every run that ended because its creator's program did. A creator
    /// that is only disconnected has not.
    pub fn ended_with(&self, creator: &CreatorName) -> impl Iterator<Item = (BlockKey, RunId)> {
        self.open_runs()
            .filter(move |open| {
                open.here && open.creator == creator && open.ends_with == EndsWith::Creator
            })
            .map(|open| (open.block, open.run.id))
    }

    /// Every run here that ends when a server stops for good. What lives
    /// elsewhere goes on.
    pub fn ends_with_server(&self) -> impl Iterator<Item = (BlockKey, RunId)> {
        self.open_runs()
            .filter(|open| open.here && open.ends_with != EndsWith::Itself)
            .map(|open| (open.block, open.run.id))
    }

    /// Whether nobody said yet that this run ended. Its block may be gone.
    #[must_use]
    pub fn is_open(&self, block: BlockKey, run: RunId) -> bool {
        self.open_runs()
            .any(|open| (open.block, open.run.id) == (block, run))
    }

    /// Every run that may be going, on a block or without one.
    fn open_runs(&self) -> impl Iterator<Item = OpenRun<'_>> {
        let blocks = self.blocks().filter_map(|block| {
            let run = block.run.as_deref()?;
            run.state.may_be_running().then(|| OpenRun {
                block: block.key,
                run,
                creator: &block.made_by.creator,
                ends_with: block.facts.ends_with,
                here: block.home == Home::Here,
            })
        });
        let stops = self.stops().map(|stop| OpenRun {
            block: stop.block,
            run: &stop.run,
            creator: &stop.creator,
            ends_with: stop.ends_with,
            here: true,
        });
        blocks.chain(stops)
    }
}

struct OpenRun<'a> {
    block: BlockKey,
    run: &'a Run,
    creator: &'a CreatorName,
    ends_with: EndsWith,
    here: bool,
}

fn fate(open: &OpenRun<'_>) -> Fate {
    let run = open.run;
    if !open.here || open.ends_with != EndsWith::Server {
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
