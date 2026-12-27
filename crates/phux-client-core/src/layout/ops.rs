//! Pure tree operations: split, resize, kill, focus movement, and leaf walks.

use super::{LayoutError, LayoutNode, LayoutState, NodePath, NodeStep, ResourceId, SplitDir};

/// Keep `state`'s focus when it is still a leaf, else fall back to the
/// first leaf (or none for an empty tree).
pub(super) fn repair_focus(state: &mut LayoutState) {
    let Some(tree) = &state.tree else {
        state.focus = None;
        return;
    };
    if !state
        .focus
        .as_ref()
        .is_some_and(|focus| tree.contains(focus))
    {
        state.focus = Some(tree.first_leaf().clone());
    }
}

/// Where index `i` lands after the element at `from` moves to `to`.
pub(super) const fn shifted_index(i: usize, from: usize, to: usize) -> usize {
    if i == from {
        to
    } else if from < i && i <= to {
        i - 1
    } else if to <= i && i < from {
        i + 1
    } else {
        i
    }
}

/// Split the leaf for `target`: it becomes the `left` child and `new_pane`
/// the `right` child of a new split along `dir` at `ratio`.
///
/// # Errors
/// * [`LayoutError::PaneNotInLayout`] if `target` is not present.
/// * [`LayoutError::InvalidRatio`] if `ratio` is NaN or outside `(0, 1)`.
pub fn split_at(
    tree: &LayoutNode,
    target: &ResourceId,
    new_pane: &ResourceId,
    dir: SplitDir,
    ratio: f32,
) -> Result<LayoutNode, LayoutError> {
    let mut out = tree.clone();
    out.split(target, new_pane.clone(), dir, ratio)?;
    Ok(out)
}

/// Replace the `ratio` of the split addressed by `path` (callers clamp).
/// `None` when `path` no longer addresses a split.
#[must_use]
pub fn set_ratio_at(tree: &LayoutNode, path: &NodePath, ratio: f32) -> Option<LayoutNode> {
    set_ratio_inner(tree, &path.0, ratio)
}

fn set_ratio_inner(node: &LayoutNode, steps: &[NodeStep], ratio: f32) -> Option<LayoutNode> {
    match node {
        LayoutNode::Split {
            dir,
            ratio: r,
            left,
            right,
        } => match steps.split_first() {
            // Path ends here: this is the split to retune.
            None => Some(LayoutNode::Split {
                dir: *dir,
                ratio,
                left: left.clone(),
                right: right.clone(),
            }),
            Some((NodeStep::Left, rest)) => {
                let new_left = set_ratio_inner(left, rest, ratio)?;
                Some(LayoutNode::Split {
                    dir: *dir,
                    ratio: *r,
                    left: Box::new(new_left),
                    right: right.clone(),
                })
            }
            Some((NodeStep::Right, rest)) => {
                let new_right = set_ratio_inner(right, rest, ratio)?;
                Some(LayoutNode::Split {
                    dir: *dir,
                    ratio: *r,
                    left: left.clone(),
                    right: Box::new(new_right),
                })
            }
        },
        // Ran off a leaf (or hit a leaf at the path tip) — the path no
        // longer names a split in this tree.
        LayoutNode::Leaf(_) => None,
    }
}

/// Remove the leaf for `target`, collapsing its parent split. `Ok(None)`
/// when it was the last leaf. Trees hold each pane once; were `target`
/// duplicated, every copy would go.
///
/// # Errors
/// [`LayoutError::PaneNotInLayout`] if `target` is not present.
pub fn kill_pane(
    tree: &LayoutNode,
    target: &ResourceId,
) -> Result<Option<LayoutNode>, LayoutError> {
    let mut slot = Some(tree.clone());
    phux_core::arrangement::remove(&mut slot, target)?;
    Ok(slot)
}

/// Whether `node` holds a leaf for `target`.
#[must_use]
pub fn contains(node: &LayoutNode, target: &ResourceId) -> bool {
    node.contains(target)
}

/// Every leaf of `node` in left-to-right depth-first order.
#[must_use]
pub fn leaves(node: &LayoutNode) -> Vec<ResourceId> {
    node.leaves().into_iter().cloned().collect()
}
