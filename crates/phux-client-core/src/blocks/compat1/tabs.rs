//! A 1.x arrangement as tabs, and back.
//!
//! Everything in it gets a key, also what no client can show. An edit moves
//! that along, and it is written back as it was.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::SessionKey;
use phux_core::block::{Axis, BlockKey, LayoutNode, Share, Stack, TabKey};
use phux_protocol::wire::frame::{
    ArrangementDoc, ArrangementGroup, ArrangementNode, EntryRef, EntryTarget, SplitDirection,
};

use super::keys::{block_key, derived, resource_key, tab_key};

/// The tabs of one session, with what 1.x needs to have them back.
#[derive(Debug, Clone)]
pub(super) struct Layout {
    pub(super) session: SessionKey,
    pub(super) groups: Vec<Group>,
    entries: BTreeMap<BlockKey, EntryRef>,
}

/// One tab.
#[derive(Debug, Clone)]
pub(super) struct Group {
    pub(super) id: [u8; 16],
    pub(super) name: Option<String>,
    pub(super) locked: bool,
    pub(super) layout: LayoutNode<Stack>,
    was: Option<Was>,
}

/// A tab as it was read.
#[derive(Debug, Clone)]
struct Was {
    group: ArrangementGroup,
    layout: LayoutNode<Stack>,
    /// A share is coarser than a 1.x ratio, so that is kept.
    ratios: BTreeMap<Share, f32>,
}

impl Group {
    pub(super) const fn new(id: [u8; 16], name: Option<String>, layout: LayoutNode<Stack>) -> Self {
        Self {
            id,
            name,
            locked: false,
            layout,
            was: None,
        }
    }

    pub(super) fn key(&self, session: SessionKey) -> TabKey {
        tab_key(session, self.id)
    }
}

impl Layout {
    pub(super) fn read(session: SessionKey, doc: &ArrangementDoc) -> Self {
        let mut out = Self {
            session,
            groups: Vec::with_capacity(doc.groups.len()),
            entries: BTreeMap::new(),
        };
        for group in &doc.groups {
            let mut ratios = BTreeMap::new();
            let layout = out.node(&group.tree, &mut ratios);
            out.groups.push(Group {
                id: group.id,
                name: group.name.clone(),
                locked: group.locked,
                was: Some(Was {
                    group: group.clone(),
                    layout: layout.clone(),
                    ratios,
                }),
                layout,
            });
        }
        out
    }

    fn node(
        &mut self,
        node: &ArrangementNode,
        ratios: &mut BTreeMap<Share, f32>,
    ) -> LayoutNode<Stack> {
        match node {
            ArrangementNode::Leaf(slot) => LayoutNode::Leaf(self.stack(slot)),
            ArrangementNode::Split {
                dir,
                ratio,
                first,
                second,
            } => {
                let share = share(*ratio);
                ratios.insert(share, *ratio);
                let (first, second) = (self.node(first, ratios), self.node(second, ratios));
                LayoutNode::split(axis(*dir), share, first, second)
            }
        }
    }

    fn stack(&mut self, slot: &EntryRef) -> Stack {
        let front = self.keep(slot);
        let mut blocks: Vec<_> = slot.tabs.iter().map(|tab| self.keep(tab)).collect();
        let at = usize::from(slot.shown_at).min(blocks.len());
        blocks.insert(at, front);
        let at = u16::try_from(at).unwrap_or(0);
        Stack::new(blocks, at).unwrap_or_else(|_| front.into())
    }

    /// The key of an entry. A second one of the same pane gets its own, which
    /// names no block.
    fn keep(&mut self, entry: &EntryRef) -> BlockKey {
        let session = self.session.as_bytes();
        let key = match &entry.target {
            EntryTarget::Member(key) => block_key(*key),
            _ => BlockKey::from_bytes(derived("remote", &[session, &entry.entry])),
        };
        let key = if self.entries.contains_key(&key) {
            BlockKey::from_bytes(derived("again", &[session, &entry.entry]))
        } else {
            key
        };
        let entry = EntryRef::new(entry.entry, entry.target.clone());
        self.entries.insert(key, entry);
        key
    }

    /// The entry of a block, if it has one.
    pub(super) fn entry(&self, block: BlockKey) -> Option<&EntryRef> {
        self.entries.get(&block)
    }

    /// Every entry that is from another host.
    pub(super) fn remote(&self) -> impl Iterator<Item = (BlockKey, &EntryRef)> {
        let all = self.entries.iter();
        all.filter(|(_, entry)| !matches!(entry.target, EntryTarget::Member(_)))
            .map(|(key, entry)| (*key, entry))
    }

    /// The tab that holds a block.
    pub(super) fn tab_of(&self, block: BlockKey) -> Option<usize> {
        let mut groups = self.groups.iter();
        groups.position(|group| group.layout.holds(block))
    }

    /// Where a tab is.
    pub(super) fn find(&self, tab: TabKey) -> Option<usize> {
        let mut groups = self.groups.iter();
        groups.position(|group| group.key(self.session) == tab)
    }

    /// The document to store. `None` when a block in it can't be named to a
    /// 1.x server. What was not edited is written as it was read, to the bit.
    pub(super) fn write(&self) -> Option<ArrangementDoc> {
        let mut used = BTreeSet::new();
        let groups = self.groups.iter().map(|group| {
            let same = group.was.as_ref();
            let same = same.filter(|was| was.layout == group.layout);
            let tree = match same {
                Some(was) => was.group.tree.clone(),
                None => self.written(&group.layout, group.was.as_ref(), &mut used)?,
            };
            Some(ArrangementGroup {
                id: group.id,
                name: group.name.clone(),
                tree,
                locked: group.locked,
            })
        });
        let groups = groups.collect::<Option<_>>()?;
        Some(ArrangementDoc { groups })
    }

    fn written(
        &self,
        node: &LayoutNode<Stack>,
        was: Option<&Was>,
        used: &mut BTreeSet<[u8; 16]>,
    ) -> Option<ArrangementNode> {
        let split = match node {
            LayoutNode::Leaf(stack) => {
                let front = stack.default_front();
                let mut slot = self.new_entry(front, used)?;
                for block in stack.blocks().iter().filter(|block| **block != front) {
                    slot.tabs.push(self.new_entry(*block, used)?);
                }
                let at = stack.blocks().iter().position(|block| *block == front)?;
                slot.shown_at = u16::try_from(at).ok()?;
                return Some(ArrangementNode::Leaf(slot));
            }
            LayoutNode::Split(split) => split,
        };
        let kept = was.and_then(|was| was.ratios.get(&split.share)).copied();
        Some(ArrangementNode::Split {
            dir: direction(split.axis),
            ratio: kept.unwrap_or_else(|| ratio(split.share)),
            first: Box::new(self.written(&split.first, was, used)?),
            second: Box::new(self.written(&split.second, was, used)?),
        })
    }

    fn new_entry(&self, block: BlockKey, used: &mut BTreeSet<[u8; 16]>) -> Option<EntryRef> {
        let mut entry = if let Some(entry) = self.entries.get(&block) {
            entry.clone()
        } else {
            let id = derived("entry", &[self.session.as_bytes(), block.as_bytes()]);
            EntryRef::new(id, EntryTarget::Member(resource_key(block)?))
        };
        while !used.insert(entry.entry) {
            entry.entry = derived("entry", &[&entry.entry]);
        }
        Some(entry)
    }
}

const fn axis(dir: SplitDirection) -> Axis {
    match dir {
        SplitDirection::Horizontal => Axis::Row,
        SplitDirection::Vertical => Axis::Column,
    }
}

pub(super) const fn direction(axis: Axis) -> SplitDirection {
    match axis {
        Axis::Row => SplitDirection::Horizontal,
        Axis::Column => SplitDirection::Vertical,
    }
}

/// The nearest share. 1.x allows a part no share is small enough for.
fn share(ratio: f32) -> Share {
    let whole = f64::from(Share::WHOLE);
    let part = (f64::from(ratio) * whole).round().clamp(1.0, whole - 1.0);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "between 1 and 9,999"
    )]
    let part = part as u16;
    Share::new(part).unwrap_or(Share::HALF)
}

pub(super) fn ratio(share: Share) -> f32 {
    f32::from(share.get()) / f32::from(Share::WHOLE)
}
