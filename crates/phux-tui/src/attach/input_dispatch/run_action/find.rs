//! `find-in-panes` and `find-jump`: search every pane, then go to a hit
//! ([`crate::attach::find`]).

use crate::attach::find;
use crate::attach::input_dispatch::ReattachTarget;
use crate::attach::input_dispatch::args::{
    ordered_workspace_panes, resource_id_arg, str_arg, usize_arg,
};
use crate::attach::jobs::{Job, JobKind, Toast};
use crate::render::overlay::{PromptOverlay, ToastOverlay};

use super::sessions::open_satellite_pane;
use super::{ActionCall, focus_in_window};

/// Prompt for the text, or search every pane for `text` as a job whose
/// hits open as a picker.
pub(in crate::attach) fn find_in_panes(
    ActionCall {
        resolved,
        ctx,
        effects,
        ..
    }: ActionCall<'_, '_>,
) {
    let Some(text) = str_arg(resolved, "text") else {
        ctx.overlays
            .push(Box::new(PromptOverlay::find_in_panes(ctx.theme)));
        return;
    };
    let Some(dial) = ctx.control_dial.cloned() else {
        ctx.overlays.push(Box::new(ToastOverlay::new(
            "Find in all panes failed",
            vec!["No dedicated control dial to search on.".to_owned()],
            ctx.theme,
        )));
        return;
    };
    let notice = Toast::new("Find in all panes", format!("Searching for \"{text}\"…"));
    effects.job = Some(Job::new(JobKind::Find, find::run(dial, text)).with_notice(notice));
}

/// `find-jump { resource, text, nth, session? }`: go to the pane, here, in
/// its session, or on its satellite, and open copy mode on the match once it
/// has loaded. A pane that can't be reached says why.
pub(in crate::attach) fn find_jump(
    ActionCall {
        resolved,
        ctx,
        effects,
        ..
    }: ActionCall<'_, '_>,
) {
    let (Some(pane), Some(text)) = (resource_id_arg(resolved), str_arg(resolved, "text")) else {
        effects.bell = true;
        return;
    };
    let nth = usize_arg(resolved, "nth").unwrap_or(0);
    let session = str_arg(resolved, "session");
    let here = ordered_workspace_panes(ctx.workspace)
        .into_iter()
        .find(|(_, id)| *id == pane);
    if let Some((window, _)) = here {
        find::arm(pane.clone(), text, nth);
        focus_in_window(ctx, effects, window, pane);
        return;
    }
    // A satellite's pane opens here through the hub, as choosing its session
    // does; its session name could name a local one, so it is not followed.
    if let Some(host) = pane.host() {
        let name = session.map_or_else(|| pane.to_string(), |name| format!("{host}/{name}"));
        find::arm(pane.clone(), text, nth);
        open_satellite_pane(ctx, effects, pane, name);
        return;
    }
    // Another session's pane is reached by switching to it.
    let Some(name) = session else {
        effects.bell = true;
        *ctx.rename_notice = Some(format!("{pane} is in no session to switch to"));
        return;
    };
    find::arm(pane.clone(), text, nth);
    effects.reattach = Some(ReattachTarget::Existing {
        name,
        id: None,
        window: None,
        pane: None,
        resource: Some(pane),
    });
}

#[cfg(test)]
mod tests;
