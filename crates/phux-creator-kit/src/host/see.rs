//! What a test can see of the host.

use phux_core::ProcIdentity;
use phux_core::block::{
    Block, BlockKey, CreatorGeneration, CreatorName, Model, Opaque, Outcome, Run, RunId, RunState,
};
use phux_resource::creator::{
    Access, Ask, Cut, Declaration, LogRecord, SnapshotValue, Status, Tag,
};

use super::live::Live;
use super::{Host, is_open};

impl Host {
    /// Everything a creator said that it may not say.
    #[must_use]
    pub fn faults(&self) -> Vec<String> {
        self.see(|state| state.faults.clone())
    }

    /// Fields creators sent that this build does not know.
    #[must_use]
    pub fn notes(&self) -> Vec<String> {
        self.see(|state| state.notes.clone())
    }

    /// Messages creators said they do not know.
    #[must_use]
    pub fn unknown(&self) -> Vec<String> {
        self.see(|state| state.unknown.clone())
    }

    /// How often something was said about a run that was closed here.
    #[must_use]
    pub fn late(&self) -> usize {
        self.see(|state| state.late)
    }

    /// What a creator declared, once it is registered.
    #[must_use]
    pub fn declaration(&self, creator: &CreatorName) -> Option<Declaration> {
        self.see(|state| state.registered(creator)?.declaration.clone())
    }

    /// A creator's registration, while it is connected.
    #[must_use]
    pub fn generation(&self, creator: &CreatorName) -> Option<CreatorGeneration> {
        self.see(|state| state.registered(creator)?.generation)
    }

    /// Whether a creator has given its whole list since it registered.
    #[must_use]
    pub fn listed(&self, creator: &CreatorName) -> bool {
        self.see(|state| state.registered(creator).is_some_and(|conn| conn.listed))
    }

    /// Everything stored about blocks.
    #[must_use]
    pub fn model(&self) -> Model {
        self.see(|state| state.records.model().clone())
    }

    /// One block's row.
    #[must_use]
    pub fn block(&self, key: BlockKey) -> Option<Block> {
        self.see(|state| state.records.model().block(key).cloned())
    }

    /// One block's current run.
    #[must_use]
    pub fn run(&self, key: BlockKey) -> Option<Run> {
        self.see(|state| state.records.run(key).cloned())
    }

    /// How a run ended, also after its block is gone.
    #[must_use]
    pub fn ended(&self, key: BlockKey, run: RunId) -> Option<Outcome> {
        self.see(|state| state.ended.get(&(key, run)).cloned())
    }

    /// Every block of a creator, by key.
    #[must_use]
    pub fn blocks_of(&self, creator: &CreatorName) -> Vec<Block> {
        self.see(|state| {
            let blocks = state.records.model().blocks();
            blocks
                .filter(|block| block.made_by.creator == *creator)
                .cloned()
                .collect()
        })
    }

    /// Whether a creator is connected and registered.
    #[must_use]
    pub fn is_up(&self, creator: &CreatorName) -> bool {
        self.see(|state| state.registered(creator).is_some())
    }

    /// The last state a block reported.
    #[must_use]
    pub fn status(&self, key: BlockKey) -> Status {
        self.live(key, |live| live.status.clone())
    }

    /// The questions a block is asking.
    #[must_use]
    pub fn asks(&self, key: BlockKey) -> Vec<Ask> {
        self.live(key, |live| live.asks.values().cloned().collect())
    }

    /// The records of one of a block's logs.
    #[must_use]
    pub fn log(&self, key: BlockKey, output: &str) -> Vec<LogRecord> {
        self.live(key, |live| {
            let log = live.logs.iter().find(|(name, _)| **name == *output);
            log.map_or_default(|(_, log)| log.records.clone())
        })
    }

    /// The newest value of one of a block's snapshots.
    #[must_use]
    pub fn snapshot(&self, key: BlockKey, output: &str) -> Option<SnapshotValue> {
        self.live(key, |live| {
            let mut all = live.snapshots.iter();
            all.find(|(name, _)| **name == *output)
                .map(|(_, value)| value.clone())
        })
    }

    /// The number of a stream's last chunk, and every byte since it began.
    #[must_use]
    pub fn stream(&self, key: BlockKey, output: &str) -> (u64, Vec<u8>) {
        self.live(key, |live| {
            let stream = live.streams.iter().find(|(name, _)| **name == *output);
            stream.map_or_default(|(_, stream)| (stream.seq, stream.bytes.clone()))
        })
    }

    /// The pictures a stream started over from.
    #[must_use]
    pub fn cuts(&self, key: BlockKey, output: &str) -> Vec<Cut> {
        self.live(key, |live| {
            let stream = live.streams.iter().find(|(name, _)| **name == *output);
            stream.map_or_default(|(_, stream)| stream.cuts.clone())
        })
    }

    /// What a block last asked to be kept for a later run.
    #[must_use]
    pub fn kept(&self, key: BlockKey) -> Option<Opaque> {
        self.see(|state| state.kept.get(&key).cloned())
    }

    /// The names of the events a block announced.
    #[must_use]
    pub fn events(&self, key: BlockKey) -> Vec<Tag> {
        self.live(key, |live| {
            live.events.iter().map(|(name, _)| name.clone()).collect()
        })
    }

    pub(super) fn live<R: Default>(&self, key: BlockKey, f: impl FnOnce(&Live) -> R) -> R {
        self.see(|state| state.live.get(&key).map_or_default(f))
    }

    /// Numbers missing from one of a block's logs: records its creator
    /// counted and core never got.
    #[must_use]
    pub fn gaps(&self, key: BlockKey, output: &str) -> Vec<(u64, u64)> {
        self.live(key, |live| {
            let log = live.logs.iter().find(|(name, _)| **name == *output);
            log.map_or_default(|(_, log)| log.gaps.clone())
        })
    }

    /// Everything this host knows of a creator's blocks that a read may not
    /// change, in a form that only compares.
    #[must_use]
    pub fn fingerprint(&self, creator: &CreatorName) -> String {
        self.see(|state| {
            let blocks = state.records.model().blocks();
            let ours = blocks.filter(|block| block.made_by.creator == *creator);
            let all = ours.map(|block| {
                let live = state.live.get(&block.key);
                let kept = state.kept.get(&block.key);
                format!("{block:?} {live:?} {kept:?}\n")
            });
            all.collect()
        })
    }

    /// Runs whose block is gone and whose creator has not said what became
    /// of them.
    #[must_use]
    pub fn owed_stops(&self) -> Vec<(BlockKey, RunId)> {
        self.see(|state| {
            let stops = state.records.model().stops();
            stops.map(|stop| (stop.block, stop.run.id)).collect()
        })
    }

    /// Stops that were answered, and with which message.
    #[must_use]
    pub fn settled(&self) -> Vec<(BlockKey, String)> {
        self.see(|state| state.settled.clone())
    }

    /// Runs that look alive and that no live registration holds. There are
    /// none once every creator has given its list.
    #[must_use]
    pub fn orphans(&self) -> Vec<BlockKey> {
        self.see(|state| {
            let blocks = state.records.model().blocks();
            blocks
                .filter(|block| {
                    let run = block.run.as_ref();
                    run.is_some_and(|run| is_open(run.state) && run.state != RunState::Lost)
                        && state.owner(block.key).is_none()
                })
                .map(|block| block.key)
                .collect()
        })
    }

    /// The way into phux a run was given.
    #[must_use]
    pub fn access(&self, key: BlockKey, run: RunId) -> Option<Access> {
        self.see(|state| state.starts.get(&(key, run))?.access.clone())
    }

    /// This host has seen that process itself, so a creator that names it is
    /// believed.
    pub fn saw(&self, proc: ProcIdentity) {
        self.with(|state| state.seen.push(proc));
    }
}
