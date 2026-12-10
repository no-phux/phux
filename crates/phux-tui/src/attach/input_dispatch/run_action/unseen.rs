//! `next-unseen`: what nobody has looked at yet, across sessions.

use phux_protocol::ids::ResourceId;

use crate::attach::input_dispatch::ReattachTarget;
use crate::attach::input_dispatch::args::{focus_terminal, ordered_workspace_panes};
use crate::attach::sidebar_zones::resource_session;

use super::ActionCall;

/// Focus the next pane in the walk: panes waiting on a person (this
/// session's in tab and pane order, then other sessions'), then panes that
/// finished or rang their bell, then panes that printed, oldest first within
/// each. Landing shows the pane, which clears its mark. Saves one return origin, as `next-attention` does. Nothing to
/// visit: bell.
pub(in crate::attach) fn next_unseen(
    ActionCall {
        ctx,
        focused,
        panes,
        effects,
        ..
    }: ActionCall<'_, '_>,
) {
    let ordered = ordered_workspace_panes(ctx.workspace);
    let peers = &ctx.peers;
    // Another session's pane is reached by switching to that session.
    let session_of = |pane: &ResourceId| {
        (peers.resources.iter())
            .find(|info| info.id == *pane)
            .and_then(|info| resource_session(info, peers.windows))
            .filter(|id| Some(*id) != peers.focused_session)
            .and_then(|id| peers.sessions.iter().find(|session| session.id == id))
    };
    let mut waiting: Vec<ResourceId> = (ordered.iter())
        .filter(|(_, id)| panes.get(id).is_some_and(|slot| slot.attention))
        .map(|(_, id)| id.clone())
        .collect();
    let mut elsewhere: Vec<ResourceId> = (peers.foreign_attention.iter())
        .filter(|id| session_of(id).is_some())
        .cloned()
        .collect();
    elsewhere.sort();
    waiting.extend(elsewhere);
    let reachable =
        |id: &ResourceId| ordered.iter().any(|(_, pane)| pane == id) || session_of(id).is_some();
    let Some(target) = ctx.unseen.next(&waiting, focused, reachable) else {
        effects.bell = true;
        return;
    };
    let session = session_of(&target).map(|session| (session.name.clone(), session.id));
    ctx.attention_navigation.save_origin_once(focused);
    if let Some((name, id)) = session {
        effects.reattach = Some(ReattachTarget::Existing {
            name,
            id: Some(id),
            window: None,
            pane: None,
            resource: Some(target),
        });
        return;
    }
    if let Some((window, _)) = ordered.iter().find(|(_, id)| *id == target) {
        focus_terminal(ctx.workspace, *window, target.clone());
        effects.layout_mutated = true;
        effects.set_focus = Some(target);
    }
}
