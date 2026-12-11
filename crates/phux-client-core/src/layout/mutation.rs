//! Pure, I/O-free edits of a handle-space [`ArrangementDoc`], shared by the
//! CLI's headless layout operations and the mobile bindings.

use phux_protocol::ResourceId;
use thiserror::Error;

use super::{
    ArrangementDoc, LayoutError, LayoutNode, SplitDir, kill_pane, leaves, repair_focus, split_at,
};

/// One pure mutation of a decoded [`ArrangementDoc`].
///
/// Split anchors and move/swap operands address a slot through any of its
/// tabs. Close and slot edits act on the named tab.
#[derive(Debug, Clone, PartialEq)]
pub enum LayoutMutation {
    /// Insert `new_pane` beside `target`.
    Split {
        /// Existing pane whose leaf is replaced by a split.
        target: ResourceId,
        new_pane: ResourceId,
        dir: SplitDir,
        /// Fraction assigned to the existing target, in `(0, 1)`.
        ratio: f32,
    },
    /// [`Self::Split`] without changing the serialized active window or focus,
    /// so headless spawn placement cannot publish shared focus.
    SplitPreservingFocus {
        /// Existing pane whose leaf is replaced by a split.
        target: ResourceId,
        new_pane: ResourceId,
        dir: SplitDir,
        /// Fraction assigned to the existing target, in `(0, 1)`.
        ratio: f32,
    },
    /// Remove `source` from its old parent (collapsing it), then insert it
    /// beside `target`.
    Move {
        /// Existing pane to relocate.
        source: ResourceId,
        target: ResourceId,
        dir: SplitDir,
        /// Fraction assigned to `target`, in `(0, 1)`.
        ratio: f32,
    },
    /// Exchange two leaf positions without changing split geometry.
    Swap {
        first: ResourceId,
        second: ResourceId,
    },
    /// Remove `target`, collapsing its parent split (never the final pane).
    Close { target: ResourceId },
    /// Make `pane` the last tab of the slot showing `to`
    /// (`docs/organization.md#slot-tabs`).
    SlotAdd {
        /// The pane to make a tab, taken from wherever it is.
        pane: ResourceId,
        /// Any tab of the slot it joins.
        to: ResourceId,
    },
    /// Give the tab `pane` a leaf of its own, split beside its slot.
    SlotOut {
        pane: ResourceId,
        dir: SplitDir,
        /// Fraction left to the slot, in `(0, 1)`.
        ratio: f32,
    },
    /// Move the stored default of `pane`'s slot `delta` places, wrapping:
    /// what a fresh attach and older clients show.
    SlotStep {
        pane: ResourceId,
        /// Places to move; negative moves back.
        delta: isize,
    },
}

/// Why [`apply_mutation`] refused.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum MutationError {
    /// An existing tree operation rejected the request.
    #[error(transparent)]
    Layout(#[from] LayoutError),
    /// A mutation named a pane outside this workspace.
    #[error("pane is not in this session layout: {0:?}")]
    ForeignTarget(ResourceId),
    /// A split tried to insert an id already present in the workspace.
    #[error("pane is already in this session layout: {0:?}")]
    DuplicatePane(ResourceId),
    /// A two-target operation named the same pane or slot twice.
    #[error("layout operation requires two distinct panes")]
    SamePane,
    /// Closing the final pane would produce an unencodable empty workspace.
    #[error("cannot close the final pane in a persisted layout")]
    LastPane,
    /// A slot tab edit named a pane that is no tab of any slot.
    #[error("pane is not a tab of a slot: {0:?}")]
    NotATab(ResourceId),
}

/// Apply one mutation without doing I/O.
///
/// # Errors
///
/// Rejects missing/duplicate targets, invalid ratios, same-pane operations,
/// and closing the final pane.
pub fn apply_mutation(
    workspace: &mut ArrangementDoc,
    mutation: &LayoutMutation,
) -> Result<(), MutationError> {
    match mutation {
        LayoutMutation::Split {
            target,
            new_pane,
            dir,
            ratio,
        } => apply_split(workspace, target, new_pane, *dir, *ratio, true),
        LayoutMutation::SplitPreservingFocus {
            target,
            new_pane,
            dir,
            ratio,
        } => apply_split(workspace, target, new_pane, *dir, *ratio, false),
        LayoutMutation::Move {
            source,
            target,
            dir,
            ratio,
        } => apply_move(workspace, source, target, *dir, *ratio),
        LayoutMutation::Swap { first, second } => apply_swap(workspace, first, second),
        LayoutMutation::Close { target } => apply_close(workspace, target),
        LayoutMutation::SlotAdd { pane, to } => workspace.add_tab(pane, to),
        LayoutMutation::SlotOut { pane, .. } | LayoutMutation::SlotStep { pane, .. }
            if workspace.slot_of(pane).is_none() =>
        {
            Err(MutationError::NotATab(pane.clone()))
        }
        LayoutMutation::SlotOut { pane, dir, ratio } => workspace.take_tab(pane, *dir, *ratio),
        LayoutMutation::SlotStep { pane, delta } => workspace
            .step_default(pane, *delta)
            .map(|_| ())
            .ok_or_else(|| MutationError::NotATab(pane.clone())),
    }
}

/// The tree of `workspace.windows[index]`, blaming `blame` when the window
/// carries no tree at all.
fn window_tree<'a>(
    workspace: &'a ArrangementDoc,
    index: usize,
    blame: &ResourceId,
) -> Result<&'a LayoutNode, MutationError> {
    workspace.groups[index]
        .state
        .tree
        .as_ref()
        .ok_or_else(|| MutationError::ForeignTarget(blame.clone()))
}

/// The index of the window holding `target`, or [`MutationError::ForeignTarget`].
fn require_window(workspace: &ArrangementDoc, target: &ResourceId) -> Result<usize, MutationError> {
    workspace
        .group_of(target)
        .ok_or_else(|| MutationError::ForeignTarget(target.clone()))
}

/// Split `target` to make room for `new_pane`, moving focus to the new pane
/// only when `focus_new_pane` is set.
fn apply_split(
    workspace: &mut ArrangementDoc,
    target: &ResourceId,
    new_pane: &ResourceId,
    dir: SplitDir,
    ratio: f32,
    focus_new_pane: bool,
) -> Result<(), MutationError> {
    if workspace.group_of(new_pane).is_some() {
        return Err(MutationError::DuplicatePane(new_pane.clone()));
    }
    let index = require_window(workspace, target)?;
    let tree = window_tree(workspace, index, target)?;
    let target = workspace.shown_leaf(target);
    workspace.groups[index].state.tree = Some(split_at(tree, target, new_pane, dir, ratio)?);
    if focus_new_pane {
        workspace.groups[index].state.focus = Some(new_pane.clone());
        workspace.active = index;
    }
    Ok(())
}

/// Exchange the leaf positions of `first` and `second` across every window.
fn apply_swap(
    workspace: &mut ArrangementDoc,
    first: &ResourceId,
    second: &ResourceId,
) -> Result<(), MutationError> {
    let first = workspace.shown_leaf(first).clone();
    let second = workspace.shown_leaf(second).clone();
    if first == second {
        return Err(MutationError::SamePane);
    }
    let first_group = require_window(workspace, &first)?;
    let second_group = require_window(workspace, &second)?;
    let mut swap_in_group = |index: usize| {
        let state = &mut workspace.groups[index].state;
        if let Some(tree) = state.tree.as_ref() {
            state.tree = Some(swap_leaves(tree, &first, &second));
        }
        // Keep each group's focused terminal when it remains in that group.
        repair_focus(state);
    };
    swap_in_group(first_group);
    if first_group != second_group {
        swap_in_group(second_group);
    }
    Ok(())
}

/// Remove `target`, refusing to close the workspace's final pane.
fn apply_close(workspace: &mut ArrangementDoc, target: &ResourceId) -> Result<(), MutationError> {
    workspace.close_pane(target).map_err(|err| match err {
        LayoutError::LastPane => MutationError::LastPane,
        LayoutError::PaneNotInLayout(id) => MutationError::ForeignTarget(id),
        err @ LayoutError::InvalidRatio(_) => MutationError::Layout(err),
    })
}

fn apply_move(
    workspace: &mut ArrangementDoc,
    source: &ResourceId,
    target: &ResourceId,
    dir: SplitDir,
    ratio: f32,
) -> Result<(), MutationError> {
    let source = workspace.shown_leaf(source).clone();
    let target = workspace.shown_leaf(target).clone();
    if source == target {
        return Err(MutationError::SamePane);
    }
    let source_index = require_window(workspace, &source)?;
    let target_index = require_window(workspace, &target)?;
    // Validate the destination and ratio before collapsing the source so the
    // public pure helper is transactional on ordinary validation errors.
    let target_tree = window_tree(workspace, target_index, &target)?;
    let _ = split_at(target_tree, &target, &source, dir, ratio)?;

    if source_index == target_index {
        move_within_window(workspace, source_index, &source, &target, dir, ratio)
    } else {
        move_across_windows(
            workspace,
            (source_index, target_index),
            &source,
            &target,
            dir,
            ratio,
        )
    }
}

/// Re-place `source` next to `target` inside the single window holding both:
/// collapse the source leaf first, then split the collapsed tree.
fn move_within_window(
    workspace: &mut ArrangementDoc,
    index: usize,
    source: &ResourceId,
    target: &ResourceId,
    dir: SplitDir,
    ratio: f32,
) -> Result<(), MutationError> {
    let tree = window_tree(workspace, index, source)?;
    let collapsed = kill_pane(tree, source)?.ok_or(MutationError::LastPane)?;
    let moved = split_at(&collapsed, target, source, dir, ratio)?;
    workspace.groups[index].state.tree = Some(moved);
    workspace.groups[index].state.focus = Some(source.clone());
    workspace.active = index;
    Ok(())
}

/// Move `source` out of its window and into `target`'s, repairing the vacated
/// window's focus and pruning it if it emptied.
fn move_across_windows(
    workspace: &mut ArrangementDoc,
    (source_index, target_index): (usize, usize),
    source: &ResourceId,
    target: &ResourceId,
    dir: SplitDir,
    ratio: f32,
) -> Result<(), MutationError> {
    let source_tree = window_tree(workspace, source_index, source)?;
    workspace.groups[source_index].state.tree = kill_pane(source_tree, source)?;
    repair_focus(&mut workspace.groups[source_index].state);

    let target_tree = window_tree(workspace, target_index, target)?;
    workspace.groups[target_index].state.tree =
        Some(split_at(target_tree, target, source, dir, ratio)?);
    workspace.groups[target_index].state.focus = Some(source.clone());
    workspace.active = target_index;
    workspace.prune_empty_groups();
    Ok(())
}

/// Append each group of `fallback` none of whose panes `workspace` arranges
/// yet, along with any slot tabs belonging to those groups. Leaves `active`
/// alone unless `workspace` had no groups.
pub fn adopt_unarranged_groups(workspace: &mut ArrangementDoc, fallback: &ArrangementDoc) {
    let was_empty = workspace.groups.is_empty();
    for group in &fallback.groups {
        let Some(tree) = group.state.tree.as_ref() else {
            continue;
        };
        let group_leaves = leaves(tree);
        let group_slots: Vec<_> = fallback
            .slots
            .iter()
            .filter(|slot| group_leaves.contains(slot.showing()))
            .collect();
        let all_unarranged = group_leaves
            .iter()
            .chain(group_slots.iter().flat_map(|slot| slot.strip.iter()))
            .all(|pane| workspace.group_of(pane).is_none());
        if all_unarranged {
            let mut adopted = group.clone();
            if workspace.groups.iter().any(|g| g.id == adopted.id) {
                adopted.id = super::identity::unused_id(&workspace.groups);
            }
            workspace.groups.push(adopted);
            workspace.slots.extend(group_slots.into_iter().cloned());
        }
    }
    if was_empty {
        workspace.active = fallback
            .active
            .min(workspace.groups.len().saturating_sub(1));
    }
}

pub(super) fn swap_leaves(
    node: &LayoutNode,
    first: &ResourceId,
    second: &ResourceId,
) -> LayoutNode {
    match node {
        LayoutNode::Leaf(id) if id == first => LayoutNode::Leaf(second.clone()),
        LayoutNode::Leaf(id) if id == second => LayoutNode::Leaf(first.clone()),
        LayoutNode::Leaf(id) => LayoutNode::Leaf(id.clone()),
        LayoutNode::Split {
            dir,
            ratio,
            left,
            right,
        } => LayoutNode::Split {
            dir: *dir,
            ratio: *ratio,
            left: Box::new(swap_leaves(left, first, second)),
            right: Box::new(swap_leaves(right, first, second)),
        },
    }
}
