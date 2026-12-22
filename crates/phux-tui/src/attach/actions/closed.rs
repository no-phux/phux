//! Folding a closed pane out of its window, and where focus goes.

use phux_protocol::ResourceId;

use super::ActionError;
use crate::layout::{self, ArrangementDoc, LayoutNode, LayoutState};

/// Fold a closed Terminal out of `state`. Focus stays put unless `dying` held
/// it; then it goes to the newest pane of `trail` (the panes visited, oldest
/// first) still in this window, else to the leaf beside `dying`. Folding the
/// last leaf empties the state.
///
/// # Errors
/// [`ActionError::EmptyTree`] on an empty state; [`ActionError::Layout`] when
/// `dying` is not a leaf (the caller drops the slot either way).
fn apply_terminal_closed(
    state: &LayoutState,
    dying: &ResourceId,
    trail: &[ResourceId],
) -> Result<LayoutState, ActionError> {
    let tree = state.tree.as_ref().ok_or(ActionError::EmptyTree)?;
    let Some(left) = layout::kill_pane(tree, dying)? else {
        return Ok(LayoutState::default());
    };
    let beside = leaf_beside(tree, dying);
    let focus = (state.focus.iter())
        .chain(trail.iter().rev())
        .chain(beside.as_ref())
        .find(|id| left.contains(id))
        .unwrap_or_else(|| left.first_leaf())
        .clone();
    Ok(LayoutState {
        tree: Some(left),
        focus: Some(focus),
    })
}

/// Take `pane` out of `workspace`. In a stack the next pane takes its place;
/// alone in its split position the position goes, with focus as
/// [`apply_terminal_closed`] hands it on. An emptied tab is left for
/// [`ArrangementDoc::prune_empty_groups`], so tab indexes stay put.
///
/// # Errors
/// [`ActionError::Layout`] when `pane` is not arranged.
pub(in crate::attach) fn fold_out(
    workspace: &mut ArrangementDoc,
    pane: &ResourceId,
    trail: &[ResourceId],
) -> Result<(), ActionError> {
    let index = (workspace.group_of(pane))
        .ok_or_else(|| layout::LayoutError::PaneNotInLayout(pane.clone()))?;
    if workspace.drop_tab(pane).is_none() {
        let state = &mut workspace.groups[index].state;
        *state = apply_terminal_closed(state, pane, trail)?;
    }
    Ok(())
}

/// The leaf of `leaf`'s sibling subtree that touches it: the sibling's
/// first leaf when `leaf` is on the left, its last when on the right.
fn leaf_beside(node: &LayoutNode, leaf: &ResourceId) -> Option<ResourceId> {
    let LayoutNode::Split { left, right, .. } = node else {
        return None;
    };
    match (&**left, &**right) {
        (LayoutNode::Leaf(id), sibling) if id == leaf => Some(sibling.first_leaf().clone()),
        (sibling, LayoutNode::Leaf(id)) if id == leaf => sibling.leaves().last().copied().cloned(),
        _ => leaf_beside(left, leaf).or_else(|| leaf_beside(right, leaf)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{SplitDir, split_at};

    fn t(id: u32) -> ResourceId {
        ResourceId::local(id)
    }

    fn two_pane() -> LayoutState {
        let tree = split_at(
            &LayoutNode::Leaf(t(1)),
            &t(1),
            &t(2),
            SplitDir::Horizontal,
            0.5,
        );
        LayoutState {
            tree: Some(tree.unwrap()),
            focus: Some(t(1)),
        }
    }

    fn leaves(state: &LayoutState) -> Vec<ResourceId> {
        layout::leaves(state.tree.as_ref().expect("tree"))
    }

    #[test]
    fn apply_terminal_closed_folds_known_leaves_only() {
        let mut state = two_pane();
        state.focus = Some(t(2));
        let out = apply_terminal_closed(&state, &t(1), &[]).unwrap();
        assert!(matches!(out.tree.as_ref().unwrap(), LayoutNode::Leaf(p) if *p == t(2)));
        assert_eq!(out.focus, Some(t(2)));
        let out = apply_terminal_closed(&LayoutState::single(t(1)), &t(1), &[]).unwrap();
        assert!(out.tree.is_none() && out.focus.is_none());
        assert!(matches!(
            apply_terminal_closed(&LayoutState::single(t(1)), &t(99), &[]),
            Err(ActionError::Layout(_))
        ));
        assert!(matches!(
            apply_terminal_closed(&LayoutState::default(), &t(1), &[]),
            Err(ActionError::EmptyTree)
        ));
    }

    /// 1 | 2 | 3, focused on `focus`.
    fn three_across(focus: u32) -> LayoutState {
        let tree = two_pane().tree.unwrap();
        let tree = split_at(&tree, &t(2), &t(3), SplitDir::Horizontal, 0.5).unwrap();
        LayoutState {
            tree: Some(tree),
            focus: Some(t(focus)),
        }
    }

    /// A close never sends focus to the first pane: an unfocused pane's close
    /// leaves it alone, and a focused one hands it back to the pane focused
    /// before it, else to the pane beside it.
    #[test]
    fn apply_terminal_closed_keeps_or_hands_back_focus() {
        let out = apply_terminal_closed(&three_across(3), &t(2), &[]).unwrap();
        assert_eq!(leaves(&out), vec![t(1), t(3)]);
        assert_eq!(out.focus, Some(t(3)), "an unfocused close keeps focus");

        let out = apply_terminal_closed(&three_across(3), &t(3), &[t(1), t(3)]).unwrap();
        assert_eq!(out.focus, Some(t(1)), "back to the pane focused before");
        // 1, then 2, then 3: closing 3, then 2, ends on 1.
        let trail = [t(1), t(2), t(3), t(2)];
        let out = apply_terminal_closed(&three_across(3), &t(3), &trail[..3]);
        assert_eq!(
            out.as_ref().ok().and_then(|out| out.focus.clone()),
            Some(t(2))
        );
        let out = out.and_then(|out| apply_terminal_closed(&out, &t(2), &trail));
        assert_eq!(
            out.ok().and_then(|out| out.focus),
            Some(t(1)),
            "the newest pane still open"
        );

        // No usable history: the pane beside the closed one.
        let out = apply_terminal_closed(&three_across(3), &t(3), &[]).unwrap();
        assert_eq!(out.focus, Some(t(2)));
        let out = apply_terminal_closed(&three_across(2), &t(2), &[t(9)]).unwrap();
        assert_eq!(
            out.focus,
            Some(t(3)),
            "history outside the window is ignored"
        );
        let out = apply_terminal_closed(&three_across(1), &t(1), &[]).unwrap();
        assert_eq!(out.focus, Some(t(2)));
        // ((1 | 2) / 3): 3's neighbour across the split is the nearer 2.
        let tree = two_pane().tree.unwrap();
        let state = LayoutState {
            tree: Some(split_at(&tree, &t(2), &t(3), SplitDir::Vertical, 0.5).unwrap()),
            focus: Some(t(3)),
        };
        let out = apply_terminal_closed(&state, &t(3), &[]).unwrap();
        assert_eq!(out.focus, Some(t(2)));
    }
}
