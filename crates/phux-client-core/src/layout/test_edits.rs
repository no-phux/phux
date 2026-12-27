//! The edits that tests make to an arrangement to see what living code does
//! with them.

use phux_protocol::ResourceId;
use phux_protocol::ids::ResourceKey;

use super::wire::HandleMap;
use super::{ArrangementDoc, SplitDir, split_at};

/// The key of pane `n`.
pub(super) fn key(n: u8) -> ResourceKey {
    ResourceKey::new([n; 16]).unwrap()
}

/// Panes 1 to `last`, each under its [`key`].
pub(super) fn handles(last: u8) -> HandleMap {
    let mut map = HandleMap::new();
    for n in 1..=last {
        map.insert(key(n), ResourceId::local(u32::from(n)));
    }
    map
}

impl ArrangementDoc {
    pub(super) fn split_pane(
        &mut self,
        beside: &ResourceId,
        new: &ResourceId,
        dir: SplitDir,
        ratio: f32,
    ) {
        let index = self.group_of(beside).unwrap();
        let state = &mut self.groups[index].state;
        let tree = state.tree.as_ref().unwrap();
        state.tree = Some(split_at(tree, beside, new, dir, ratio).unwrap());
        state.focus = Some(new.clone());
        self.active = index;
    }

    pub(super) fn move_pane(&mut self, pane: &ResourceId, beside: &ResourceId) {
        self.close_pane(pane).unwrap();
        self.split_pane(beside, pane, SplitDir::Vertical, 0.5);
    }

    pub(super) fn swap_panes(&mut self, index: usize, a: &ResourceId, b: &ResourceId) {
        let state = &mut self.groups[index].state;
        let tree = state.tree.as_ref().unwrap();
        state.tree = Some(super::slots::swap_leaves(tree, a, b));
    }
}
