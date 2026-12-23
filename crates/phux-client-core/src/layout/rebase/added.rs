//! New panes in a tab both clients changed. A split or a pane stacked into a
//! tab says where it goes by the pane beside it, so it can be lifted out of
//! one copy and put into another.

use phux_protocol::ResourceId;

use super::Sides;
use crate::layout::mutation::swap_leaves;
use crate::layout::{ArrangementDoc, LayoutNode, SplitDir, kill_pane, split_at};

/// Where a new pane was put.
enum Place {
    /// Split off `beside`.
    Split {
        beside: ResourceId,
        dir: SplitDir,
        ratio: f32,
        /// Whether it is the left or top side.
        first: bool,
    },
    /// Last in the stack holding `on`.
    Stack { on: ResourceId },
}

/// Merge both sides without the panes each added to tabs `base` has, then put
/// those panes back. `None` when that does not settle it: the sides still
/// conflict, or a pane's neighbor is gone.
pub(super) fn merge(sides: &Sides<'_>) -> Option<ArrangementDoc> {
    let (ours, our_panes) = lift(sides.base, sides.ours)?;
    let (theirs, their_panes) = lift(sides.base, sides.theirs)?;
    let mut merged = Sides {
        base: sides.base,
        ours: &ours,
        theirs: &theirs,
    }
    .merge()
    .ok()?;
    for (pane, place) in their_panes.into_iter().chain(our_panes) {
        put(&mut merged, &pane, &place)?;
    }
    sides.check(&merged).ok()?;
    Some(merged)
}

/// `side` without the panes it added to tabs it shares with `base`, and
/// where each went, in the order to put them back.
fn lift(
    base: &ArrangementDoc,
    side: &ArrangementDoc,
) -> Option<(ArrangementDoc, Vec<(ResourceId, Place)>)> {
    let mut left = side.clone();
    let mut lifted = Vec::new();
    loop {
        let added: Vec<ResourceId> = (left.groups.iter().enumerate())
            .filter(|(_, group)| base.groups.iter().any(|old| old.id == group.id))
            .flat_map(|(index, _)| left.panes_in(index))
            .filter(|pane| base.group_of(pane).is_none())
            .collect();
        if added.is_empty() {
            lifted.reverse();
            return Some((left, lifted));
        }
        // The last one split in is the one whose neighbor is a lone pane.
        let (pane, place) =
            (added.into_iter()).find_map(|pane| Some((pane.clone(), take(&mut left, &pane)?)))?;
        lifted.push((pane, place));
    }
}

/// Take `pane` out of `doc`; where it was. `None`, with `doc` unchanged, when
/// that cannot be told by one neighbor.
fn take(doc: &mut ArrangementDoc, pane: &ResourceId) -> Option<Place> {
    if let Some(slot) = doc.slot_of(pane) {
        let last = slot.strip.len() - 1;
        if slot.strip.last() != Some(pane) || slot.default == last {
            return None;
        }
        let on = slot.strip.first()?.clone();
        doc.drop_tab(pane)?;
        return Some(Place::Stack { on });
    }
    let index = doc.group_of(pane)?;
    let state = &mut doc.groups[index].state;
    let tree = state.tree.as_ref()?;
    let place = beside(tree, pane)?;
    state.tree = kill_pane(tree, pane).ok()?;
    if state.focus.as_ref() == Some(pane) {
        state.focus = state.tree.as_ref().map(|tree| tree.first_leaf().clone());
    }
    Some(place)
}

/// The split holding `pane` and one other pane.
fn beside(node: &LayoutNode, pane: &ResourceId) -> Option<Place> {
    let LayoutNode::Split {
        dir,
        ratio,
        left,
        right,
    } = node
    else {
        return None;
    };
    let split = |beside: &ResourceId, first| Place::Split {
        beside: beside.clone(),
        dir: *dir,
        ratio: *ratio,
        first,
    };
    match (&**left, &**right) {
        (LayoutNode::Leaf(a), LayoutNode::Leaf(b)) if a == pane => Some(split(b, true)),
        (LayoutNode::Leaf(a), LayoutNode::Leaf(b)) if b == pane => Some(split(a, false)),
        _ => beside(left, pane).or_else(|| beside(right, pane)),
    }
}

/// Put `pane` where it was, next to its neighbor wherever that is now.
fn put(doc: &mut ArrangementDoc, pane: &ResourceId, place: &Place) -> Option<()> {
    match place {
        Place::Stack { on } => doc.add_tab(pane, on).ok(),
        Place::Split {
            beside,
            dir,
            ratio,
            first,
        } => {
            let shown = doc.shown_leaf(beside).clone();
            let index = doc.group_of(&shown)?;
            let state = &mut doc.groups[index].state;
            let mut tree = split_at(state.tree.as_ref()?, &shown, pane, *dir, *ratio).ok()?;
            if *first {
                tree = swap_leaves(&tree, &shown, pane);
            }
            state.tree = Some(tree);
            Some(())
        }
    }
}
