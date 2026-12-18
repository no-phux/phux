//! Session handlers: cycling, switching, creating, renaming, detaching, and
//! satellite sessions.

use phux_protocol::ResourceId;

use crate::attach::actions::{Adopt, PendingWindow};
use crate::attach::input_dispatch::args::{
    name_arg, resource_id_arg, session_id_arg, str_arg, tab_arg, usize_arg,
};
use crate::attach::input_dispatch::ctx::DispatchCtx;
use crate::attach::input_dispatch::effects::{ActionEffects, ReattachTarget};
use crate::attach::input_dispatch::pickers::window_holding;
use crate::render::overlay::PromptOverlay;

use super::{ActionCall, attach_frame, attach_in_flight, focus_in_window, spawn_place};

/// `next-session`: the session after this one by name.
pub(in crate::attach) fn next_session(ActionCall { ctx, effects, .. }: ActionCall<'_, '_>) {
    step_session(ctx, effects, 1);
}

/// `previous-session`: the session before this one by name.
pub(in crate::attach) fn previous_session(ActionCall { ctx, effects, .. }: ActionCall<'_, '_>) {
    step_session(ctx, effects, -1);
}

/// `detach`: the effect pass sends `DETACH`.
pub(in crate::attach) const fn detach(ActionCall { effects, .. }: ActionCall<'_, '_>) {
    effects.detach = true;
}

/// Rename the attached session (`name`), or prompt for a name that commits
/// back through here. The send happens in `apply_action_effects`.
pub(in crate::attach) fn rename_session(
    ActionCall {
        resolved,
        ctx,
        effects,
        ..
    }: ActionCall<'_, '_>,
) {
    if let Some(name) = name_arg(resolved) {
        effects.rename_session = Some(name);
    } else {
        ctx.overlays.push(Box::new(PromptOverlay::rename_session(
            ctx.session_name,
            ctx.theme,
        )));
        effects.layout_mutated = true;
    }
}

/// Re-attach to another session. Optional `window`/`pane` make it a
/// one-step cross-session pick, `id`/`resource` pin identity, and `host`
/// takes the [`open_satellite_session`] path.
pub(in crate::attach) fn switch_session(
    ActionCall {
        resolved,
        ctx,
        effects,
        ..
    }: ActionCall<'_, '_>,
) {
    let Some(name) = name_arg(resolved) else {
        tracing::warn!(
            args = ?resolved.args,
            "switch-session missing/bad `name` arg",
        );
        effects.bell = true;
        return;
    };
    if let Some(host) = str_arg(resolved, "host") {
        open_satellite_session(ctx, effects, &host, &name);
        return;
    }
    let window = tab_arg(resolved);
    let pane = usize_arg(resolved, "pane");
    effects.reattach = Some(ReattachTarget::Existing {
        name,
        id: session_id_arg(resolved),
        window,
        pane,
        resource: resource_id_arg(resolved),
    });
}

/// `switch-host { host, name }`: re-attach this terminal to
/// session `name` on another machine (`host` is a `phux.hosts/v1` row name).
pub(in crate::attach) fn switch_host(
    ActionCall {
        resolved, effects, ..
    }: ActionCall<'_, '_>,
) {
    let (Some(host), Some(name)) = (str_arg(resolved, "host"), name_arg(resolved)) else {
        tracing::warn!(args = ?resolved.args, "switch-host needs `host` and `name` args");
        effects.bell = true;
        return;
    };
    effects.switch_host = Some((host, name));
}

/// `switch-session { name, host }` for a session on a satellite of this hub.
///
/// `ATTACH` is session-scoped and session ids are not federation-routable,
/// so the session's active pane is opened as a window here and
/// attached through the relay (`ATTACH_RESOURCE`), like a `spawn --satellite`
/// pane; choosing it again focuses that window. The window holds the real
/// Terminal, so closing it kills the pane on the satellite (a full cross-host
/// attach is `phux attach --remote`). It opens once the attach answers, and
/// typing until then goes nowhere; a refusal bells with a notice and leaves
/// the layout untouched, or opens the pane down when the satellite is only
/// unreachable.
///
/// Bells when the host is unreachable or has no such session or active pane.
fn open_satellite_session(
    ctx: &mut DispatchCtx<'_>,
    effects: &mut ActionEffects,
    host: &str,
    name: &str,
) {
    let Some(target) = satellite_session_pane(ctx.peers.hosts, host, name) else {
        tracing::warn!(
            host,
            session = name,
            "switch-session: no reachable satellite session by that name",
        );
        effects.bell = true;
        return;
    };
    open_satellite_pane(ctx, effects, target, format!("{host}/{name}"));
}

/// Focus the window holding the satellite pane `target`, or attach it
/// through the hub as a new window named `name` that opens once the attach
/// answers ([`open_satellite_session`]).
pub(super) fn open_satellite_pane(
    ctx: &mut DispatchCtx<'_>,
    effects: &mut ActionEffects,
    target: ResourceId,
    name: String,
) {
    if let Some(index) = window_holding(ctx.workspace, &target) {
        focus_in_window(ctx, effects, index, target);
        return;
    }
    if ctx.leaves.is_process(&target) {
        effects.bell = true;
        return;
    }
    if attach_in_flight(ctx.pending_windows, &target) {
        ctx.hold_typing(true);
        return;
    }
    let request_id = ctx.take_request_id();
    ctx.pending_windows.insert(
        request_id,
        PendingWindow {
            name,
            adopt: Some(Adopt::Existing {
                pane: target.clone(),
                hold: true,
            }),
        },
    );
    // The pane exists already, so there is no spawn: attach it. Its
    // bootstrap seeds the slot, and the reply decides whether the window
    // opens (`server_frame::handler`).
    effects
        .command_frames
        .push(attach_frame(request_id, target));
}

/// The hub-routable pane behind a satellite session name, or `None` when
/// the host is absent, unreachable, or reported no active pane.
fn satellite_session_pane(
    hosts: &[phux_protocol::wire::info::HostInventory],
    host: &str,
    name: &str,
) -> Option<ResourceId> {
    hosts
        .iter()
        .find(|inventory| inventory.host.as_str() == host && inventory.is_reachable())?
        .sessions
        .iter()
        .find(|session| session.name == name)?
        .active_resource
        .clone()
}

fn remember_session(ctx: &mut DispatchCtx<'_>) {
    let name = ctx.session_name.clone();
    ctx.focus_history.remember_session(&name);
}

pub(super) fn reattach_named(ctx: &mut DispatchCtx<'_>, effects: &mut ActionEffects, name: String) {
    remember_session(ctx);
    effects.reattach = Some(ReattachTarget::Existing {
        name,
        id: None,
        window: None,
        pane: None,
        resource: None,
    });
}

/// Switch to the session `step` away in name order (`1` next, `-1` previous).
fn step_session(ctx: &mut DispatchCtx<'_>, effects: &mut ActionEffects, step: i32) {
    let mut names: Vec<&str> = ctx
        .peers
        .sessions
        .iter()
        .map(|session| session.name.as_str())
        .collect();
    names.sort_unstable();
    let Some(name) = phux_client_core::organization::adjacent_name(&names, ctx.session_name, step)
    else {
        effects.bell = true;
        return;
    };
    reattach_named(ctx, effects, name.to_owned());
}

/// Switch to the session this client attached to before the current one.
pub(in crate::attach) fn last_session(ActionCall { ctx, effects, .. }: ActionCall<'_, '_>) {
    let history: Vec<&str> = ctx
        .focus_history
        .session_names()
        .iter()
        .map(String::as_str)
        .collect();
    let Some(name) = phux_client_core::organization::last_name(&history, ctx.session_name) else {
        effects.bell = true;
        return;
    };
    let name = name.to_owned();
    reattach_named(ctx, effects, name);
}

/// Create a named session, refusing a name collision, or prompt for a name;
/// an unaddressable name is refused. Directory and host follow the focus.
pub(in crate::attach) fn new_session(
    ActionCall {
        resolved,
        ctx,
        focused,
        panes,
        effects,
    }: ActionCall<'_, '_>,
) {
    let place = spawn_place(resolved, focused, panes);
    match name_arg(resolved) {
        Some(name) => match phux_client::rename::check_session_name(&name) {
            Ok(()) => {
                remember_session(ctx);
                effects.reattach = Some(ReattachTarget::Create {
                    name,
                    directory: place.directory,
                    host: place.host,
                });
            }
            Err(invalid) => {
                *ctx.rename_notice = Some(format!("could not create session {name}: {invalid}"));
            }
        },
        None => ctx
            .overlays
            .push(Box::new(PromptOverlay::new_session(ctx.theme))),
    }
}
