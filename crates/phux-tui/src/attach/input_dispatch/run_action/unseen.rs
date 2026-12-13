//! `next-unseen`: what nobody has looked at yet, across sessions.

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::info::SessionInfo;

use crate::attach::input_dispatch::ReattachTarget;
use crate::attach::input_dispatch::args::{focus_terminal, ordered_workspace_panes};
use crate::attach::input_dispatch::ctx::DispatchCtx;
use crate::attach::input_dispatch::effects::ActionEffects;
use crate::attach::sidebar_zones::{PeerInputs, resource_session};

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
    let session_of = |pane: &ResourceId| other_session(peers, pane);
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
    ctx.attention_navigation.save_origin_once(focused);
    go_to_pane(ctx, effects, &ordered, target);
}

/// The other session holding `pane`, reached by switching to it.
pub(super) fn other_session<'p>(
    peers: &'p PeerInputs<'_>,
    pane: &ResourceId,
) -> Option<&'p SessionInfo> {
    (peers.resources.iter())
        .find(|info| info.id == *pane)
        .and_then(|info| resource_session(info, peers.windows))
        .filter(|id| Some(*id) != peers.focused_session)
        .and_then(|id| peers.sessions.iter().find(|session| session.id == id))
}

/// Switch to the session holding `target`, or focus it in its tab here
/// (`ordered` is [`ordered_workspace_panes`]).
pub(super) fn go_to_pane(
    ctx: &mut DispatchCtx<'_>,
    effects: &mut ActionEffects,
    ordered: &[(usize, ResourceId)],
    target: ResourceId,
) {
    if let Some(session) = other_session(&ctx.peers, &target) {
        effects.reattach = Some(ReattachTarget::Existing {
            name: session.name.clone(),
            id: Some(session.id),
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
