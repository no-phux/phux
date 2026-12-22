//! What a locked tab keeps: something in it that is staying.

use std::collections::BTreeSet;

use super::answer::Refusal;
use super::work::Work;
use crate::block::model::Model;
use crate::block::record::OnEnd;
use crate::block::run::{CloseTarget, RunState};
use crate::block::session::Tab;
use crate::keys::{BlockKey, TabKey};

impl Work<'_> {
    /// Every tab that may have lost a block that was staying, or its unlocked
    /// state: touched ones, those of touched blocks, and those a new close
    /// reaches.
    pub(super) fn tabs_losing_blocks(&self) -> BTreeSet<TabKey> {
        let mut tabs = self.touched.tabs.clone();
        let mut blocks = self.touched.blocks.clone();
        for close in &self.touched.closes {
            match self.model.closes.get(close).map(|close| close.target) {
                Some(CloseTarget::Block(key)) => blocks.extend(self.model.with_bound(key)),
                Some(CloseTarget::Tab(key)) => {
                    tabs.insert(key);
                    let held = self.model.tab(key).into_iter().flat_map(Tab::blocks);
                    blocks.extend(held.flat_map(|block| self.model.with_bound(block)));
                }
                Some(CloseTarget::Session(key)) => tabs.extend(self.model.tabs_of(key)),
                None => {}
            }
        }
        for block in blocks {
            tabs.extend(self.model.tabs_with(block));
        }
        tabs
    }

    /// A locked tab keeps at least one block that is staying.
    pub(super) fn check_locks(&self, tabs: &BTreeSet<TabKey>) -> Result<(), Refusal> {
        for key in tabs {
            let (was, is) = (self.before.tab(*key), self.model.tab(*key));
            let left = is.map(|tab| self.staying(&self.model, tab));
            let Some(was) = was.filter(|tab| tab.locked) else {
                if left == Some(0) && is.is_some_and(|tab| tab.locked) {
                    return Err(Refusal::NothingToLock(*key));
                }
                continue;
            };
            // A tab with nothing staying already is not what this emptied,
            // unless it takes the tab itself.
            let emptied = left.is_none_or(|left| left == 0 && self.staying(self.before, was) > 0);
            if emptied {
                return Err(Refusal::TabLocked(*key));
            }
        }
        Ok(())
    }

    /// How many of a tab's blocks are neither closing nor on their way out. To
    /// 1.x a block that is asked to stop is still there.
    fn staying(&self, model: &Model, tab: &Tab) -> usize {
        let stays = |key: &BlockKey| {
            let leaving = model.block(*key).is_none_or(|block| {
                let state = block.run.as_ref().map(|run| run.state);
                let ends = state == Some(RunState::Stopping) && block.on_end == OnEnd::Remove;
                ends && !self.given.line1
            });
            !leaving && !model.is_closing(*key)
        };
        tab.blocks().filter(stays).count()
    }

    /// Looking at every tab must find what looking at a few did.
    #[cfg(debug_assertions)]
    pub(super) fn assert_no_other_lock(&self, found: &Result<(), Refusal>) {
        crate::block::map::uncounted(|| {
            let all = self.before.tabs().chain(self.model.tabs());
            let all = all.map(|tab| tab.key).collect();
            assert_eq!(self.check_locks(&all).is_ok(), found.is_ok());
        });
    }
}
