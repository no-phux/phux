//! `navigate-back` and `navigate-forward`: the panes, tabs, sessions and
//! machines this client visited, oldest to newest.

use crate::attach::input_dispatch::args::ordered_workspace_panes;

use super::ActionCall;
use super::unseen::{go_to_pane, other_session};

/// `navigate-back`: the place visited before this one that still exists.
pub(in crate::attach) fn navigate_back(call: ActionCall<'_, '_>) {
    navigate(call, true);
}

/// `navigate-forward`: undo a `navigate-back`.
pub(in crate::attach) fn navigate_forward(call: ActionCall<'_, '_>) {
    navigate(call, false);
}

fn navigate(ActionCall { ctx, effects, .. }: ActionCall<'_, '_>, back: bool) {
    let ordered = ordered_workspace_panes(ctx.workspace);
    let peers = &ctx.peers;
    let live =
        |pane: &_| ordered.iter().any(|(_, id)| id == pane) || other_session(peers, pane).is_some();
    let Some(target) = ctx.focus_history.visits.step(back, live) else {
        effects.bell = true;
        return;
    };
    if let Some((host, session)) = ctx.focus_history.visits.elsewhere() {
        effects.switch_host = Some((host.to_owned(), session.to_owned()));
        return;
    }
    go_to_pane(ctx, effects, &ordered, target);
}
