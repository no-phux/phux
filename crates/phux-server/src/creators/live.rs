//! What the registry knows about running blocks and does not store, and how
//! much of anything one creator may have.

use std::collections::{BTreeMap, VecDeque};

use phux_core::block::{BlockKey, CreatorName};
use phux_resource::creator::{
    Ask, AskId, MAX_BLOCKS, MAX_OPEN_ASKS, MAX_OPEN_ASKS_BYTES, Refused, Status, status_line,
};

use super::registry::{Failed, Registry};
use super::{Around, Keep, News};

/// Most ids of its own one creator may ever use. Each leaves a record for
/// good, because it may be of something a person closed, and forgetting that
/// would bring it back.
pub const MAX_IDS: usize = 4 * MAX_BLOCKS;

/// Most bytes all blocks of one creator may have saved together.
pub const MAX_SAVED_TOTAL: u64 = 64 * 1024 * 1024;

/// Settled questions of one block that are remembered, so that none of them
/// is asked again.
pub const SETTLED_ASKS: usize = 256;

/// One running block's state and open questions.
#[derive(Debug, Default)]
pub(super) struct Live {
    pub(super) status: Status,
    pub(super) asks: BTreeMap<AskId, Ask>,
    /// Questions that were answered or withdrawn, the newest last.
    settled: VecDeque<AskId>,
}

impl Live {
    /// Ask, or say why not. Whether anything is new: asking the same again is
    /// what a creator does after it comes back.
    pub(super) fn ask(&mut self, ask: &Ask) -> Result<bool, Refused> {
        ask.check()?;
        if self.settled.contains(&ask.id) {
            let why = format!("asks {} again after it was settled", ask.id);
            return Err(Refused::new(why));
        }
        if let Some(old) = self.asks.get(&ask.id) {
            if old == ask {
                return Ok(false);
            }
            if ask.revision <= old.revision {
                let why = format!("changed {} without raising its revision", ask.id);
                return Err(Refused::new(why));
            }
        } else if self.asks.len() >= MAX_OPEN_ASKS {
            let why = format!("asks more than {MAX_OPEN_ASKS} things at once");
            return Err(Refused::new(why));
        }
        let size = |ask: &Ask| serde_json::to_vec(ask).map_or(usize::MAX, |json| json.len());
        let others = self.asks.values().filter(|open| open.id != ask.id);
        let total = others.map(size).fold(size(ask), usize::saturating_add);
        if total > MAX_OPEN_ASKS_BYTES {
            let why = format!("its open questions are over {MAX_OPEN_ASKS_BYTES} bytes together");
            return Err(Refused::new(why));
        }
        self.asks.insert(ask.id.clone(), ask.clone());
        Ok(true)
    }

    pub(super) fn settle(&mut self, ask: &AskId) -> bool {
        let was_open = self.asks.remove(ask).is_some();
        if was_open {
            self.settled.push_back(ask.clone());
            if self.settled.len() > SETTLED_ASKS {
                self.settled.pop_front();
            }
        }
        was_open
    }
}

impl<K: Keep, A: Around> Registry<K, A> {
    /// Let whoever looks at a block read why it did not start. Its creator has
    /// no run there to say it in.
    pub(super) fn says_why(&mut self, block: BlockKey, why: &str) {
        self.live.entry(block).or_default().status.note = status_line(why);
        self.around.news(News::Live(block));
    }

    /// What was said of an earlier run is not of this one.
    pub(super) fn says_nothing(&mut self, block: BlockKey) {
        let live = self.live.get_mut(&block);
        if live.is_some_and(|live| live.status.note.take().is_some()) {
            self.around.news(News::Live(block));
        }
    }

    /// What a block says it is doing.
    #[must_use]
    pub fn status(&self, block: BlockKey) -> Status {
        let live = self.live.get(&block);
        live.map_or_else(Status::default, |live| live.status.clone())
    }

    /// The questions a block is asking.
    #[must_use]
    pub fn asks(&self, block: BlockKey) -> Vec<Ask> {
        let live = self.live.get(&block);
        live.map_or_else(Vec::new, |live| live.asks.values().cloned().collect())
    }

    pub(super) fn check_room(&self, creator: &CreatorName, more: usize) -> Result<(), Failed> {
        let blocks = self.model.blocks();
        let has = blocks.filter(|block| block.made_by.creator == *creator);
        if has.count() + more <= MAX_BLOCKS {
            return Ok(());
        }
        Err(Failed::Not(format!("it may have {MAX_BLOCKS} blocks")))
    }

    pub(super) fn check_ids(&self, creator: &CreatorName) -> Result<(), Failed> {
        if self.ids.get(creator).copied().unwrap_or(0) < MAX_IDS {
            return Ok(());
        }
        let why = format!("it has used {MAX_IDS} ids of its own; a thing keeps the id it had");
        Err(Failed::Not(why))
    }

    /// Whether a block may save this many bytes in place of what it has.
    pub(super) fn check_saved(&self, block: BlockKey, bytes: usize) -> Result<(), Failed> {
        let Some(creator) = self.model.block(block).map(|block| &block.made_by.creator) else {
            return Ok(());
        };
        let others = self.saved.iter().filter(|(key, _)| {
            let other = self.model.block(**key);
            **key != block && other.is_some_and(|other| other.made_by.creator == *creator)
        });
        let total = others.map(|(_, bytes)| bytes).sum::<u64>() + bytes as u64;
        if total <= MAX_SAVED_TOTAL {
            return Ok(());
        }
        let why = format!("its blocks may save {MAX_SAVED_TOTAL} bytes together");
        Err(Failed::Not(why))
    }
}
