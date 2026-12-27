//! What the registry knows about running blocks and does not store, and how
//! much of anything one creator may have.

use std::collections::{BTreeMap, VecDeque};

use phux_core::Stamp;
use phux_core::block::{Block, BlockKey, CreatorName};
use phux_resource::creator::{
    Activity, Ask, AskId, MAX_BLOCKS, MAX_OPEN_ASKS, MAX_OPEN_ASKS_BYTES, Refused, Status,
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
    status: Status,
    pub(super) asks: BTreeMap<AskId, Ask>,
    /// Whether it asked something after it last said to do something else.
    asked_last: bool,
    /// The last revision of each question that was answered or withdrawn, the
    /// newest last.
    settled: VecDeque<(AskId, u64)>,
}

impl Live {
    /// Ask, or say why not. Whether anything is new: asking the same again is
    /// what a creator does after it comes back.
    pub(super) fn ask(&mut self, ask: &Ask) -> Result<bool, Refused> {
        ask.check()?;
        let is_over = |(id, revision): &(AskId, u64)| *id == ask.id && ask.revision <= *revision;
        if self.settled.iter().any(is_over) {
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
        let is_new = !self.asks.contains_key(&ask.id);
        let size = |ask: &Ask| serde_json::to_vec(ask).map_or(usize::MAX, |json| json.len());
        let others = self.asks.values().filter(|open| open.id != ask.id);
        let total = others.map(size).fold(size(ask), usize::saturating_add);
        if total > MAX_OPEN_ASKS_BYTES {
            let why = format!("its open questions are over {MAX_OPEN_ASKS_BYTES} bytes together");
            return Err(Refused::new(why));
        }
        self.asks.insert(ask.id.clone(), ask.clone());
        self.asked_last |= is_new;
        Ok(true)
    }

    /// Take what it says of itself. Whether anything is new.
    pub(super) fn says(&mut self, status: &Status) -> bool {
        if self.status == *status {
            return false;
        }
        if self.status.activity != status.activity {
            self.asked_last = false;
        }
        self.status = status.clone();
        true
    }

    /// What it says of itself. While a question is open that came after that,
    /// it waits for a person.
    fn status(&self) -> Status {
        let mut status = self.status.clone();
        if self.asked_last && !self.asks.is_empty() {
            status.activity = Activity::NeedsYou;
        }
        status
    }

    pub(super) fn settle(&mut self, ask: &AskId) -> bool {
        let Some(was_open) = self.asks.remove(ask) else {
            return false;
        };
        self.settled.retain(|(id, _)| id != ask);
        self.settled.push_back((was_open.id, was_open.revision));
        if self.settled.len() > SETTLED_ASKS {
            self.settled.pop_front();
        }
        true
    }
}

/// Why a block could not be started, if that is so.
pub(super) fn why(block: &Block) -> Option<&str> {
    block.run.as_ref()?.why.as_deref()
}

impl<K: Keep, A: Around> Registry<K, A> {
    /// What a block says it is doing. One that could not be started has no run to
    /// say anything in: its record says why.
    #[must_use]
    pub fn status(&self, block: BlockKey) -> Status {
        let live = self.live.get(&block);
        let mut status = live.map_or_else(Status::default, Live::status);
        if let Some(why) = self.model.block(block).and_then(why) {
            status.note = Some(why.to_owned());
        }
        status
    }

    /// The questions a block is asking.
    #[must_use]
    pub fn asks(&self, block: BlockKey) -> Vec<Ask> {
        let live = self.live.get(&block);
        live.map_or_else(Vec::new, |live| live.asks.values().cloned().collect())
    }

    /// When each question ends that is asked for some time only.
    pub fn asks_end(&self) -> impl Iterator<Item = Stamp> + '_ {
        let asks = self.live.values().flat_map(|live| live.asks.values());
        asks.filter_map(|ask| ask.until)
    }

    /// Withdraw the questions whose time is over. Their creators know that
    /// time, so nothing is said to them.
    pub fn end_asks(&mut self, now: Stamp) {
        for (block, live) in &mut self.live {
            let asks = live.asks.values();
            let over = asks.filter(|ask| ask.until.is_some_and(|until| until <= now));
            let over: Vec<_> = over.map(|ask| ask.id.clone()).collect();
            for ask in &over {
                live.settle(ask);
            }
            if !over.is_empty() {
                self.around.news(News::Live(*block));
            }
        }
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
