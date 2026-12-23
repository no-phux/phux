//! A session's 1.x layout as tabs.

use std::collections::BTreeSet;

use phux_core::block::{
    Alias, Axis, Block, BlockKey, Extra, Facts, Home, Kept, LayoutNode, OnEnd, Reach, RemoteEntry,
    Share, Stack, Tab,
};
use phux_core::{
    EntryRef, EntryTarget, Group, ResourceKind, Revision, Session, SessionKey, SplitDir, Stamp,
};

use super::super::given::unknown;
use super::{Reader, block_key, derived, flavor_of, name, tab_key};

/// A session's tabs, and the blocks only they know of.
#[derive(Default)]
pub(in crate::legacy1) struct Layout {
    pub(in crate::legacy1) tabs: Vec<Tab>,
    pub(in crate::legacy1) remote: Vec<Remote>,
    /// The 1.x entries that have no place in these tabs.
    pub(in crate::legacy1) left_out: Vec<[u8; 16]>,
}

/// What a 1.x layout shows from another host.
pub(in crate::legacy1) struct Remote(pub(in crate::legacy1) RemoteEntry);

impl Remote {
    fn new(session: SessionKey, entry: [u8; 16], host: &str, id: u32) -> Self {
        Self(RemoteEntry {
            key: BlockKey::from_bytes(derived("remote", &[session.as_bytes(), &entry])),
            // All a 1.x layout could show from elsewhere.
            made_by: flavor_of(ResourceKind::Terminal, "shell"),
            host_name: host.to_owned(),
            old_id: id,
        })
    }

    pub(in crate::legacy1) fn block(&self, session: SessionKey) -> Block {
        let entry = &self.0;
        Block {
            key: entry.key,
            alias: Alias(0),
            session,
            home: Home::Unmatched {
                host_name: entry.host_name.clone(),
                old_id: entry.old_id,
            },
            borrowed: true,
            facts: Facts::UNSEEN.into(),
            made_by: entry.made_by.clone().into(),
            name: None,
            detached: None,
            bound_to: None,
            runs_in: None,
            started_by: unknown().into(),
            chosen: Kept::default(),
            acts_for: phux_core::block::ActsFor::Unknown.into(),
            reach: Reach::Granted,
            created: Stamp(0),
            on_end: OnEnd::Keep,
            run: None,
            external: None,
            needs: BTreeSet::new(),
            revision: Revision::FIRST,
            extra: Extra::new(),
        }
    }
}

/// The block a 1.x entry of a session stands for.
#[cfg(test)]
pub(in crate::legacy1) fn entry_key(session: SessionKey, entry: &EntryRef) -> BlockKey {
    match &entry.target {
        EntryTarget::Member(key) => block_key(*key),
        EntryTarget::Satellite { host, id } => Remote::new(session, entry.entry, host, *id).0.key,
    }
}

/// The name a tab made of a group has.
#[cfg(test)]
pub(in crate::legacy1) fn group_name(group: &Group) -> Option<String> {
    group.name.as_deref().and_then(name)
}

impl Reader<'_> {
    fn groups(&self, session: &Session) -> &[Group] {
        let layout = session
            .arrangement
            .and_then(|key| self.org.arrangement(&key));
        layout.map_or(&[], |layout| &layout.groups)
    }

    pub(super) fn has_remote(self, session: &Session) -> bool {
        let slots = self.groups(session).iter().flat_map(|g| g.tree.leaves());
        slots
            .flat_map(EntryRef::slot_entries)
            .any(|entry| entry.resource().is_none())
    }

    /// The tabs of a session.
    pub(in crate::legacy1) fn layout(self, session: SessionKey) -> Layout {
        let old = self.org.session(&session);
        old.map_or_else(Layout::default, |old| {
            self.layout_of(session, self.groups(old))
        })
    }

    /// The tabs `groups` would be in a session.
    pub(in crate::legacy1) fn layout_of(self, session: SessionKey, groups: &[Group]) -> Layout {
        let mut out = Layout::default();
        let mut seen = BTreeSet::new();
        for group in groups {
            let layout = self.node(session, &group.tree, &mut seen, &mut out);
            let Some(layout) = layout else {
                continue;
            };
            out.tabs.push(Tab {
                key: tab_key(session, group.id),
                session,
                name: group.name.as_deref().and_then(name),
                locked: group.locked,
                layout,
                needs: BTreeSet::new(),
                revision: Revision::FIRST,
                extra: Extra::new(),
            });
        }
        out
    }

    fn node(
        self,
        session: SessionKey,
        node: &phux_core::LayoutNode<EntryRef>,
        seen: &mut BTreeSet<BlockKey>,
        out: &mut Layout,
    ) -> Option<LayoutNode<Stack>> {
        match node {
            phux_core::LayoutNode::Leaf(slot) => {
                self.stack(session, slot, seen, out).map(LayoutNode::Leaf)
            }
            phux_core::LayoutNode::Split {
                dir,
                ratio,
                left,
                right,
            } => {
                let first = self.node(session, left, seen, out);
                let second = self.node(session, right, seen, out);
                match (first, second) {
                    (Some(first), Some(second)) => {
                        Some(LayoutNode::split(axis(*dir), share(*ratio), first, second))
                    }
                    (one, other) => one.or(other),
                }
            }
        }
    }

    fn stack(
        self,
        session: SessionKey,
        slot: &EntryRef,
        seen: &mut BTreeSet<BlockKey>,
        out: &mut Layout,
    ) -> Option<Stack> {
        let (strip, shown) = slot.strip();
        let (mut blocks, mut front) = (Vec::with_capacity(strip.len()), 0);
        for (at, entry) in strip.iter().enumerate() {
            // Losing its front, a stack shows the next one.
            if at == shown {
                front = blocks.len();
            }
            let block = match &entry.target {
                EntryTarget::Member(key) => {
                    let visible = self.org.resource(key).is_some_and(|old| {
                        old.kind != ResourceKind::Process && self.session_of(old) == session
                    });
                    visible.then(|| block_key(*key))
                }
                EntryTarget::Satellite { host, id } => {
                    let entry = Remote::new(session, entry.entry, host, *id);
                    let key = entry.0.key;
                    out.remote.push(entry);
                    Some(key)
                }
            };
            match block.filter(|block| seen.insert(*block)) {
                Some(block) => blocks.push(block),
                None => out.left_out.push(entry.entry),
            }
        }
        let front = front.min(blocks.len().saturating_sub(1));
        Stack::new(blocks, u16::try_from(front).ok()?).ok()
    }
}

pub(in crate::legacy1) const fn axis(dir: SplitDir) -> Axis {
    match dir {
        SplitDir::Horizontal => Axis::Row,
        SplitDir::Vertical => Axis::Column,
    }
}

/// The nearest share. 1.x allows a part no share is small enough for.
pub(in crate::legacy1) fn share(ratio: f32) -> Share {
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
