//! Arrangement edits (`close-view`, `reopen-views`) that arrived before the
//! initial layout read: held and applied to the workspace the read adopts,
//! then saved, instead of being dropped on the bootstrap fallback (#1475).

use std::collections::{HashMap, HashSet};

use phux_protocol::ResourceId;

use crate::attach::pane_state::PaneSlot;
use crate::layout::ArrangementDoc;

/// One arrangement edit held until the layout read completes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::attach) enum DeferredArrangementEdit {
    /// Fold `target` out of whatever window holds it after the read.
    CloseView { target: ResourceId },
    /// Show every session member the adopted arrangement leaves out.
    ReopenViews,
    /// Give `pane` a tab of its own unless the adopted arrangement has it: a
    /// new pane whose place was lost to another client's edit.
    Place { pane: ResourceId },
}

/// Apply `edits` to the workspace the layout read adopted; `true` when it
/// changed and must be saved. Edits naming a pane it lacks do nothing.
pub(in crate::attach) fn apply_deferred_arrangement_edits(
    edits: &mut Vec<DeferredArrangementEdit>,
    workspace: &mut ArrangementDoc,
    geometry: &mut crate::layout::ClientGeometry,
    members: &HashSet<ResourceId>,
    panes: &HashMap<ResourceId, PaneSlot>,
    zoomed: &mut Option<ResourceId>,
    focused: &mut Option<ResourceId>,
) -> bool {
    let pending = std::mem::take(edits);
    let mut changed = false;
    for edit in pending {
        changed |= match edit {
            DeferredArrangementEdit::CloseView { target } => {
                apply_close_view(workspace, &target, zoomed, focused)
            }
            DeferredArrangementEdit::ReopenViews => {
                apply_reopen_views(workspace, members, panes, focused)
            }
            DeferredArrangementEdit::Place { pane } => {
                place(workspace, &pane, members, panes, focused)
            }
        };
        geometry.reconcile(workspace);
    }
    changed
}

/// Fold `target` out of its window. `false` when the adopted layout does
/// not show it.
fn apply_close_view(
    workspace: &mut ArrangementDoc,
    target: &ResourceId,
    zoomed: &mut Option<ResourceId>,
    focused: &mut Option<ResourceId>,
) -> bool {
    if let Err(err) = crate::attach::actions::fold_out(workspace, target, &[]) {
        tracing::info!(
            action = "close-view",
            reason = %err,
            "arrangement save skipped"
        );
        return false;
    }
    workspace.prune_empty_groups();
    if zoomed.as_ref() == Some(target) {
        *zoomed = None;
    }
    *focused = workspace
        .active_group()
        .and_then(|group| group.focus.clone());
    true
}

/// A tab for `pane`, still running and in none.
fn place(
    workspace: &mut ArrangementDoc,
    pane: &ResourceId,
    members: &HashSet<ResourceId>,
    panes: &HashMap<ResourceId, PaneSlot>,
    focused: &mut Option<ResourceId>,
) -> bool {
    let running = members.contains(pane) || panes.contains_key(pane);
    if !running || workspace.group_of(pane).is_some() {
        return false;
    }
    workspace.add_unnamed_group(pane.clone());
    *focused = Some(pane.clone());
    true
}

/// One window per member the adopted arrangement does not show.
fn apply_reopen_views(
    workspace: &mut ArrangementDoc,
    members: &HashSet<ResourceId>,
    panes: &HashMap<ResourceId, PaneSlot>,
    focused: &mut Option<ResourceId>,
) -> bool {
    let hidden = crate::attach::session_mirror::unarranged_members(members, workspace, panes);
    if hidden.is_empty() {
        tracing::info!(
            action = "reopen-views",
            reason = "nothing hidden in the adopted layout",
            "arrangement save skipped"
        );
        return false;
    }
    let first = workspace.groups.len();
    for id in hidden {
        workspace.add_unnamed_group(id);
    }
    let _ = workspace.select(first);
    *focused = workspace
        .active_group()
        .and_then(|group| group.focus.clone());
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attach::input_dispatch::test_support::tid;

    #[test]
    fn a_queued_close_of_a_pane_the_adopted_layout_lacks_does_not_save() {
        let mut workspace = ArrangementDoc::single(tid(1));
        let before = workspace.clone();
        let mut edits = vec![DeferredArrangementEdit::CloseView { target: tid(9) }];
        let mut focused = Some(tid(1));
        let mut zoomed = Some(tid(1));
        let changed = apply_deferred_arrangement_edits(
            &mut edits,
            &mut workspace,
            &mut crate::layout::ClientGeometry::default(),
            &HashSet::new(),
            &HashMap::new(),
            &mut zoomed,
            &mut focused,
        );
        assert!(!changed);
        assert_eq!(workspace, before);
        assert_eq!(zoomed, Some(tid(1)));
    }
}
