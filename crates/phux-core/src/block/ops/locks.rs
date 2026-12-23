//! What a locked tab keeps: something in it that is staying.

use std::collections::BTreeSet;

use super::answer::Refusal;
use super::work::Work;
use crate::block::model::Model;
use crate::block::record::{Block, OnEnd};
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
        // What is bound to one that is on its way out goes with it.
        let ending = blocks.iter().copied();
        let mut ending: Vec<_> = ending.filter(|key| self.is_stopping(*key)).collect();
        let mut seen: BTreeSet<_> = ending.iter().copied().collect();
        while let Some(parent) = ending.pop() {
            let bound = self.model.children_of(parent);
            ending.extend(bound.filter(|key| seen.insert(*key)));
        }
        blocks.extend(seen);
        for block in blocks {
            tabs.extend(self.model.tabs_with(block));
        }
        tabs
    }

    /// A locked tab keeps at least one block that is staying.
    pub(super) fn check_locks(&self, tabs: &BTreeSet<TabKey>) -> Result<(), Refusal> {
        for key in tabs {
            let (was, is) = (self.before.tab(*key), self.model.tab(*key));
            let Some(was) = was.filter(|tab| tab.locked) else {
                // 1.x locks a tab that is about to empty itself, and nothing
                // else about it differs.
                let nothing = |tab: &Tab| {
                    tab.locked
                        && !self.is_kept(&self.model, tab)
                        && !(self.given.line1 && self.holds_open(tab))
                };
                if is.is_some_and(nothing) {
                    return Err(Refusal::NothingToLock(*key));
                }
                continue;
            };
            // A tab with nothing staying already is not what this emptied,
            // unless it takes the tab itself.
            let emptied =
                |tab: &Tab| !self.is_kept(&self.model, tab) && self.is_kept(self.before, was);
            if is.is_none_or(emptied) {
                return Err(Refusal::TabLocked(*key));
            }
        }
        Ok(())
    }

    /// Whether any of a tab's blocks is neither closing nor on its way out.
    fn is_kept(&self, model: &Model, tab: &Tab) -> bool {
        tab.blocks()
            .any(|key| !self.leaves(model, key) && !model.is_closing(key))
    }

    fn is_stopping(&self, key: BlockKey) -> bool {
        let run = self.model.block(key).and_then(|block| block.run.as_ref());
        run.is_some_and(|run| run.state == RunState::Stopping)
    }

    /// Whether a block's record goes once what is stopping has stopped: its
    /// own run, or that of one it is bound to.
    fn leaves(&self, model: &Model, key: BlockKey) -> bool {
        let goes = |block: &Block| {
            let state = block.run.as_ref().map(|run| run.state);
            // In 1.x what is bound to one that ends goes even if that is kept.
            let ends = block.on_end == OnEnd::Remove || (self.given.line1 && block.key != key);
            state == Some(RunState::Stopping) && ends
        };
        model.block(key).is_none() || model.chain(key, |block| block.bound_to).any(goes)
    }

    /// Whether a tab holds a block nobody is closing, stopping or not.
    fn holds_open(&self, tab: &Tab) -> bool {
        tab.blocks().any(|key| !self.model.is_closing(key))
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
