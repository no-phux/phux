//! Redo one client's edit on what the server holds now.
//!
//! A client edits its own copy of the arrangement, then replaces the stored
//! record whole. [`rebase`] is what keeps that from erasing another client's
//! edit made meanwhile: it compares the copy the edit started from (`base`)
//! with the edited copy (`ours`) and with a fresh read (`theirs`), tab by
//! tab, and applies only what this client changed. New panes both split into
//! one tab all go in ([`added`]). Any other tab both changed is a
//! [`RebaseConflict`], and then nothing is to be written.

use std::collections::HashSet;

use phux_protocol::ResourceId;
use thiserror::Error;

use super::{ArrangementDoc, Group, LayoutNode, Slot};

mod added;

/// Why an edit cannot be redone on the stored arrangement.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RebaseConflict {
    /// Both clients changed this tab: its name in quotes, or its place in the
    /// tab bar when nobody named it.
    #[error("another client changed tab {0} at the same time")]
    Tab(String),
    /// Both clients reordered the tabs, differently.
    #[error("another client reordered the tabs at the same time")]
    Order,
    /// Both clients placed or moved this pane, differently.
    #[error("another client placed pane {0} at the same time")]
    Pane(ResourceId),
}

/// The edit from `base` to `ours`, redone on `theirs`.
///
/// `gone` says a pane no longer has a place in this arrangement (it ended,
/// or moved to another session). Such a pane is taken out of `base` and
/// `ours` first, so that the server having pruned it already is not mistaken
/// for a second edit. One that `ours` places anew is kept, for the write to
/// refuse. Locks are the server's and come from `theirs`; focus and shown
/// stack tabs come from `ours` where its tab is kept.
///
/// # Errors
///
/// [`RebaseConflict`] when both sides changed the same thing.
pub fn rebase(
    base: &ArrangementDoc,
    ours: &ArrangementDoc,
    theirs: &ArrangementDoc,
    gone: impl Fn(&ResourceId) -> bool,
) -> Result<ArrangementDoc, RebaseConflict> {
    let dead: Vec<ResourceId> = base.panes().into_iter().filter(|id| gone(id)).collect();
    let (mut base, mut ours) = (base.clone(), ours.clone());
    for pane in &dead {
        base.remove_pane(pane);
        ours.remove_pane(pane);
    }
    let docs = Sides {
        base: &base,
        ours: &ours,
        theirs,
    };
    let mut merged = match docs.merge() {
        Err(RebaseConflict::Tab(label)) => added::merge(&docs).ok_or(RebaseConflict::Tab(label))?,
        merged => merged?,
    };
    let active = ours.groups.get(ours.active).map(|group| group.id);
    merged.active = (merged.groups.iter())
        .position(|group| Some(group.id) == active)
        .unwrap_or_else(|| ours.active.min(merged.groups.len().saturating_sub(1)));
    Ok(merged)
}

type GroupId = [u8; 16];

/// One tab of one side, with the stacks its leaves show.
#[derive(Clone, Copy)]
struct Tab<'a> {
    doc: &'a ArrangementDoc,
    group: &'a Group,
}

impl Tab<'_> {
    fn same_layout(self, other: Self) -> bool {
        match (&self.group.state.tree, &other.group.state.tree) {
            (Some(a), Some(b)) => same_node(a, &self.doc.slots, b, &other.doc.slots),
            (None, None) => true,
            _ => false,
        }
    }

    fn same_name(self, other: Self) -> bool {
        self.group.stored_name() == other.group.stored_name()
    }

    fn slots(self) -> Vec<Slot> {
        let tree = self.group.state.tree.as_ref();
        (self.doc.slots.iter())
            .filter(|slot| tree.is_some_and(|tree| tree.contains(slot.showing())))
            .cloned()
            .collect()
    }

    /// What the tab bar calls it: a tab is numbered from 0 unless someone
    /// gave it a name that is more than a number.
    fn conflict(self) -> RebaseConflict {
        let named = (self.group.stored_name())
            .filter(|name| !name.bytes().all(|byte| byte.is_ascii_digit()));
        RebaseConflict::Tab(named.map_or_else(
            || {
                let at = self.doc.groups.iter().position(|g| g.id == self.group.id);
                at.unwrap_or_default().to_string()
            },
            |name| format!("{name:?}"),
        ))
    }
}

/// Whether two trees store the same layout: a stack is compared by its tabs
/// and stored default, not by which of them each client shows. A ratio nobody
/// touched is bit-identical.
fn same_node(a: &LayoutNode, a_slots: &[Slot], b: &LayoutNode, b_slots: &[Slot]) -> bool {
    match (a, b) {
        (LayoutNode::Leaf(x), LayoutNode::Leaf(y)) => {
            let shown = |slots: &[Slot], leaf: &ResourceId| {
                (slots.iter())
                    .find(|slot| slot.showing() == leaf)
                    .map(|slot| (slot.strip.clone(), slot.default))
            };
            match (shown(a_slots, x), shown(b_slots, y)) {
                (None, None) => x == y,
                (x, y) => x == y,
            }
        }
        (
            LayoutNode::Split {
                dir: a_dir,
                ratio: a_ratio,
                left: a_left,
                right: a_right,
            },
            LayoutNode::Split {
                dir: b_dir,
                ratio: b_ratio,
                left: b_left,
                right: b_right,
            },
        ) => {
            a_dir == b_dir
                && a_ratio.to_bits() == b_ratio.to_bits()
                && same_node(a_left, a_slots, b_left, b_slots)
                && same_node(a_right, a_slots, b_right, b_slots)
        }
        _ => false,
    }
}

struct Sides<'a> {
    base: &'a ArrangementDoc,
    ours: &'a ArrangementDoc,
    theirs: &'a ArrangementDoc,
}

fn tab(doc: &ArrangementDoc, id: GroupId) -> Option<Tab<'_>> {
    let group = doc.groups.iter().find(|group| group.id == id)?;
    Some(Tab { doc, group })
}

fn ids(doc: &ArrangementDoc) -> Vec<GroupId> {
    doc.groups.iter().map(|group| group.id).collect()
}

impl Sides<'_> {
    /// Both edits applied, tab by tab.
    fn merge(&self) -> Result<ArrangementDoc, RebaseConflict> {
        let mut merged = ArrangementDoc::new();
        for id in self.order()? {
            if let Some((group, slots)) = self.merged(id)? {
                merged.groups.push(group);
                merged.slots.extend(slots);
            }
        }
        self.check(&merged)?;
        Ok(merged)
    }

    /// The tab `id` after both edits; `None` when one of them removed it.
    fn merged(&self, id: GroupId) -> Result<Option<(Group, Vec<Slot>)>, RebaseConflict> {
        let sides = (tab(self.base, id), tab(self.ours, id), tab(self.theirs, id));
        match sides {
            (_, None, None) => Ok(None),
            (None, None, Some(theirs)) => Ok(Some((theirs.group.clone(), theirs.slots()))),
            (None, Some(ours), None) => Ok(self.added(ours)),
            // Closing a tab the other client only renamed still closes it.
            (Some(base), None, Some(theirs)) if theirs.same_layout(base) => Ok(None),
            (Some(base), Some(ours), None) if ours.same_layout(base) && ours.same_name(base) => {
                Ok(None)
            }
            (Some(_), Some(one), None) | (Some(_), None, Some(one)) => Err(one.conflict()),
            (base, Some(ours), Some(theirs)) => both(base, ours, theirs).map(Some),
        }
    }

    /// The two edits together gave no pane two places in `merged`, and none is missing that either
    /// side added, or that both still hold.
    fn check(&self, merged: &ArrangementDoc) -> Result<(), RebaseConflict> {
        let mut placed = HashSet::new();
        for pane in merged.panes() {
            if let Some(twice) = placed.replace(pane)
                && !shows_twice(self.ours, &twice)
            {
                return Err(RebaseConflict::Pane(twice));
            }
        }
        let missing = |pane: &ResourceId, other: &ArrangementDoc| {
            !placed.contains(pane)
                && (self.base.group_of(pane).is_none() || other.group_of(pane).is_some())
        };
        let ours = self
            .ours
            .panes()
            .into_iter()
            .find(|id| missing(id, self.theirs));
        let theirs = || {
            self.theirs
                .panes()
                .into_iter()
                .find(|id| missing(id, self.ours))
        };
        ours.or_else(theirs)
            .map_or(Ok(()), |pane| Err(RebaseConflict::Pane(pane)))
    }

    /// A tab this client added. One whose panes are all new, and which the
    /// other client has placed by now, is already done.
    fn added(&self, ours: Tab<'_>) -> Option<(Group, Vec<Slot>)> {
        let mut group = ArrangementDoc::from_groups(vec![ours.group.clone()]);
        group.slots = ours.slots();
        let placed = (group.panes().iter())
            .all(|pane| self.base.group_of(pane).is_none() && self.theirs.group_of(pane).is_some());
        (!placed).then(|| (ours.group.clone(), ours.slots()))
    }

    /// Every tab id in the order the merged arrangement lists it: that of the
    /// side that reordered the tabs they share, with the other side's own
    /// tabs where they stood in it.
    fn order(&self) -> Result<Vec<GroupId>, RebaseConflict> {
        let (base, ours, theirs) = (ids(self.base), ids(self.ours), ids(self.theirs));
        let shared = |of: &[GroupId]| -> Vec<GroupId> {
            (of.iter().copied())
                .filter(|id| base.contains(id) && ours.contains(id) && theirs.contains(id))
                .collect()
        };
        let (was, mine, other) = (shared(&base), shared(&ours), shared(&theirs));
        if mine != was && other != was && mine != other {
            return Err(RebaseConflict::Order);
        }
        let (mut order, rest) = if mine == was {
            (theirs, ours)
        } else {
            (ours, theirs)
        };
        for (at, id) in rest.iter().enumerate().rev() {
            if order.contains(id) {
                continue;
            }
            let next = rest
                .get(at + 1)
                .and_then(|next| order.iter().position(|id| id == next));
            order.insert(next.unwrap_or(order.len()), *id);
        }
        Ok(order)
    }
}

/// Whether `doc` alone already places `pane` more than once.
fn shows_twice(doc: &ArrangementDoc, pane: &ResourceId) -> bool {
    doc.panes().iter().filter(|held| *held == pane).count() > 1
}

/// A tab both sides still have.
fn both(
    base: Option<Tab<'_>>,
    ours: Tab<'_>,
    theirs: Tab<'_>,
) -> Result<(Group, Vec<Slot>), RebaseConflict> {
    let layout = if base.is_some_and(|base| ours.same_layout(base)) {
        theirs
    } else if ours.same_layout(theirs) || base.is_some_and(|base| theirs.same_layout(base)) {
        ours
    } else {
        return Err(theirs.conflict());
    };
    let name = if base.is_some_and(|base| ours.same_name(base)) {
        theirs
    } else if ours.same_name(theirs) || base.is_some_and(|base| theirs.same_name(base)) {
        ours
    } else {
        return Err(theirs.conflict());
    };
    let mut group = name.group.clone();
    group.state = layout.group.state.clone();
    group.locked = theirs.group.locked;
    Ok((group, layout.slots()))
}
