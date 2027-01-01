//! Which block of each stack is in front here.

use phux_core::block::{BlockKey, Stack, TabKey};
use serde::{Deserialize, Serialize};

use super::Own;
use crate::blocks::view::SessionView;

/// A choice of what is in front of a stack. It is about that stack: it ends
/// when the block is moved in with others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Front {
    /// The others of the stack.
    pub(super) behind: Vec<BlockKey>,
    chosen: u64,
}

impl Own {
    /// The block of a stack that is shown.
    pub(super) fn in_front(&self, stack: &Stack, focus: Option<BlockKey>) -> BlockKey {
        if let Some(focus) = focus.filter(|focus| stack.holds(*focus)) {
            return focus;
        }
        let chosen = stack.blocks().iter().filter_map(|block| {
            let front = self.fronts.get(block)?;
            let same = front.behind.iter().any(|mate| stack.holds(*mate));
            same.then_some((front.chosen, *block))
        });
        chosen
            .max()
            .map_or_else(|| stack.default_front(), |(_, block)| block)
    }

    /// Put a block in front of its stack from now on. One chosen before it
    /// comes forward again when this one leaves.
    pub(super) fn choose(&mut self, view: &SessionView, tab: TabKey, block: BlockKey) {
        let stack = view.tab(tab).and_then(|tab| tab.layout.stack_of(block));
        let Some(stack) = stack else {
            return;
        };
        let others = stack.blocks().iter().copied().filter(|b| *b != block);
        let behind: Vec<_> = others.collect();
        if !behind.is_empty() {
            self.choices += 1;
            let chosen = self.choices;
            self.fronts.insert(block, Front { behind, chosen });
        }
    }

    /// Bring every choice up to date with its stack, and drop those whose
    /// block now shares its spot with others.
    pub(super) fn settle_fronts(&mut self, view: &SessionView) {
        let chosen: Vec<_> = self.fronts.keys().copied().collect();
        for block in chosen {
            let tab = view.tab_of(block);
            let stack = tab.and_then(|tab| view.tab(tab)?.layout.stack_of(block));
            let others: Vec<_> = stack
                .iter()
                .flat_map(|stack| stack.blocks())
                .copied()
                .filter(|other| *other != block)
                .collect();
            let Some(front) = self.fronts.get_mut(&block) else {
                continue;
            };
            if others.iter().any(|other| front.behind.contains(other)) {
                front.behind = others;
            } else {
                self.fronts.remove(&block);
            }
        }
        self.keep_in_front(view);
    }

    /// The keyboard keeps its block in front, also of a stack it was moved
    /// into, and when it goes elsewhere later.
    pub(super) fn keep_in_front(&mut self, view: &SessionView) {
        let focused = self
            .tab
            .and_then(|tab| Some((tab, self.tabs.get(&tab)?.focus)));
        if let Some((tab, focus)) = focused
            && !self.fronts.contains_key(&focus)
        {
            self.choose(view, tab, focus);
        }
    }
}
