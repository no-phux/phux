//! One small change to a session's tabs. It is made on whatever the server
//! holds now, so what others did since the person looked stays.

use phux_core::block::{BlockKey, LayoutError, LayoutNode, PlaceAt, Share, Stack, TabKey};

use super::answer::{no, not_found, tab_locked};
use super::tabs::{Group, Layout};
use crate::blocks::outcome::Refused;

/// What to change.
#[derive(Debug, Clone)]
pub(super) enum Edit {
    /// Put a block somewhere in this session, wherever it was.
    Place(BlockKey, PlaceAt),
    /// Take blocks out of every tab.
    Take(Vec<BlockKey>),
    Swap(BlockKey, BlockKey),
    Divider(BlockKey, BlockKey, Share),
    Front(BlockKey),
    Name(TabKey, Option<String>),
    /// Move a tab in the order.
    Order(TabKey, u16),
    /// A tab whose blocks came from another session.
    Bring {
        name: Option<String>,
        index: u16,
        layout: LayoutNode<Stack>,
    },
}

impl Layout {
    /// Make a change. `id` is that of the tab, should it make one; then that
    /// tab is returned. `shown` says which tabs a client sees: a place in the
    /// order counts only those.
    pub(super) fn edit(
        &mut self,
        edit: &Edit,
        id: [u8; 16],
        shown: &dyn Fn(&Group) -> bool,
    ) -> Result<Option<TabKey>, Box<Refused>> {
        match edit {
            Edit::Place(block, at) => return self.place(*block, at, id, shown),
            Edit::Take(blocks) => {
                for block in blocks {
                    self.take_out(*block)?;
                }
            }
            Edit::Swap(a, b) => self.swap(*a, *b)?,
            Edit::Divider(a, b, share) => {
                let tab = self.with(*a)?;
                let moved = tab.layout.set_divider(*a, *b, *share);
                moved.map_err(refused)?;
            }
            Edit::Front(block) => {
                let tab = self.with(*block)?;
                tab.layout.set_front(*block).map_err(refused)?;
            }
            Edit::Name(tab, name) => {
                let at = self.find(*tab).ok_or_else(|| gone(*tab))?;
                self.groups[at].name.clone_from(name);
            }
            Edit::Order(tab, index) => {
                let at = self.find(*tab).ok_or_else(|| gone(*tab))?;
                let group = self.groups.remove(at);
                self.insert(Some(*index), group, shown);
            }
            Edit::Bring {
                name,
                index,
                layout,
            } => {
                for block in layout.blocks() {
                    self.take_out(block)?;
                }
                let group = Group::new(id, name.clone(), layout.clone());
                return Ok(Some(self.insert(Some(*index), group, shown)));
            }
        }
        Ok(None)
    }

    fn place(
        &mut self,
        block: BlockKey,
        at: &PlaceAt,
        id: [u8; 16],
        shown: &dyn Fn(&Group) -> bool,
    ) -> Result<Option<TabKey>, Box<Refused>> {
        match at {
            PlaceAt::NewTab { index, name, .. } => {
                self.take_out(block)?;
                let group = Group::new(id, name.clone(), LayoutNode::Leaf(block.into()));
                return Ok(Some(self.insert(*index, group, shown)));
            }
            PlaceAt::Beside {
                block: beside,
                side,
                share,
            } => {
                self.apart(block, *beside)?;
                let tab = self.with(*beside)?;
                let put = tab.layout.insert_beside(block, *beside, *side, *share);
                put.map_err(refused)?;
            }
            PlaceAt::Stack { with } => {
                self.apart(block, *with)?;
                let tab = self.with(*with)?;
                tab.layout.stack_with(block, *with).map_err(refused)?;
            }
            PlaceAt::Edge { tab, side, share } => {
                let to = self.find(*tab).ok_or_else(|| gone(*tab))?;
                // It fills that tab already.
                if self.groups[to].layout.blocks().eq([block]) {
                    return Ok(None);
                }
                self.take_out(block)?;
                let to = self.find(*tab).ok_or_else(|| gone(*tab))?;
                let put = self.groups[to].layout.insert_edge(block, *side, *share);
                put.map_err(refused)?;
            }
            PlaceAt::Detached { .. } => self.take_out(block)?,
            PlaceAt::InsteadOf { .. } => return Err(super::answer::not_here()),
        }
        Ok(None)
    }

    /// Take a block out to put it by another one, which must be there.
    fn apart(&mut self, block: BlockKey, other: BlockKey) -> Result<(), Box<Refused>> {
        if block == other {
            return Err(no("invalid", "a block can't be placed by itself"));
        }
        self.with(other)?;
        self.take_out(block)
    }

    fn swap(&mut self, a: BlockKey, b: BlockKey) -> Result<(), Box<Refused>> {
        let (in_a, in_b) = (self.tab_of(a), self.tab_of(b));
        let in_a = in_a.ok_or_else(|| away(a))?;
        let in_b = in_b.ok_or_else(|| away(b))?;
        if in_a == in_b {
            return self.groups[in_a].layout.swap(a, b).map_err(refused);
        }
        let put = self.groups[in_a].layout.replace(a, b);
        put.map_err(refused)?;
        self.groups[in_b].layout.replace(b, a).map_err(refused)
    }

    /// Take a block out of its tab, if it is in one, and the tab with it when
    /// that was all.
    fn take_out(&mut self, block: BlockKey) -> Result<(), Box<Refused>> {
        let Some(at) = self.tab_of(block) else {
            return Ok(());
        };
        let left = self.groups[at].layout.retain(|other| other != block);
        match left {
            Some(layout) => self.groups[at].layout = layout,
            None if self.groups[at].locked => {
                let tab = self.groups[at].key(self.session);
                return Err(tab_locked(tab));
            }
            None => drop(self.groups.remove(at)),
        }
        Ok(())
    }

    fn insert(
        &mut self,
        index: Option<u16>,
        group: Group,
        shown: &dyn Fn(&Group) -> bool,
    ) -> TabKey {
        let key = group.key(self.session);
        let seen = self.groups.iter().enumerate();
        let mut seen = seen.filter(|(_, group)| shown(group)).map(|(at, _)| at);
        let at = index.and_then(|index| seen.nth(usize::from(index)));
        self.groups.insert(at.unwrap_or(self.groups.len()), group);
        key
    }

    fn with(&mut self, block: BlockKey) -> Result<&mut Group, Box<Refused>> {
        let at = self.tab_of(block).ok_or_else(|| away(block))?;
        Ok(&mut self.groups[at])
    }
}

fn away(block: BlockKey) -> Box<Refused> {
    no("no_place", format!("block {block} is in no tab"))
}

fn gone(tab: TabKey) -> Box<Refused> {
    Box::new(Refused {
        tabs: vec![tab],
        ..*not_found("that tab is gone")
    })
}

fn refused(why: LayoutError) -> Box<Refused> {
    no("layout", why.to_string())
}
