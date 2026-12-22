//! The action interpreter: [`run_action`] calls the handler the registry
//! row names with one [`ActionCall`]. Handlers live in submodules
//! by what they act on.

use std::collections::HashMap;

use phux_protocol::ResourceId;
use phux_protocol::wire::frame::{Command, FrameKind};

use crate::attach::actions::{Adopt, PendingWindow};
use crate::attach::pane_state::PaneSlot;

use super::args::str_arg;
use super::ctx::DispatchCtx;
use super::effects::ActionEffects;
use super::pickers::switch_window;

mod ask;
mod find;
mod navigate;
mod palette;
mod panes;
mod pick;
mod placeholders;
mod plugins;
mod popup;
mod sessions;
mod spawn;
mod unseen;
mod views;
mod windows;
pub(in crate::attach) use ask::answer_ask;
pub(in crate::attach) use pick::{ANSWER_PICK, answer_pick};
pub(in crate::attach) use popup::popup;
mod urls;
pub(in crate::attach) use urls::{
    copy_mode_key, copy_pane_id, copy_pane_link, copy_text, url_picker,
};
mod restore;
pub(in crate::attach) use restore::restore_sessions;
mod fork;
mod worktree;
pub(in crate::attach) use fork::fork_agent;

pub(in crate::attach) use find::{find_in_panes, find_jump};
pub(in crate::attach) use navigate::{navigate_back, navigate_forward};
pub(in crate::attach) use palette::{
    PALETTE_LIVE_KEY, PaletteSources, palette_rows, push_action_finder,
};
pub(in crate::attach) use panes::{
    display_panes, focus_direction, focus_sidebar, give_input, kill_focused_pane, last_pane,
    move_pane, next_pane, next_slot_tab, previous_pane, previous_slot_tab, resize_pane, set_pane,
    signal_terminal, split_pane, sync_panes, take_input, toggle_sidebar, toggle_zoom,
};
pub(in crate::attach) use plugins::{plugin_action, plugin_pane};
pub(in crate::attach) use sessions::{
    detach, last_session, new_session, next_session, previous_session, rename_session, switch_host,
    switch_session,
};
pub(in crate::attach) use spawn::{find_path, go_to_directory, insert_path, new_window};
pub(in crate::attach) use unseen::next_unseen;
#[cfg(test)]
pub(in crate::attach) use views::waiting_elsewhere;
pub(in crate::attach) use views::{
    agents_filter, extension_health, focus_pane, next_attention, push_agent_fleet,
    push_context_menu, push_copy_mode, push_getting_started, push_session_picker, push_settings,
    push_window_picker, rec_mark, reload_config, report_bug, return_from_attention, scroll,
    toggle_project_group,
};
#[cfg(test)]
pub(super) use windows::kill_window_confirm;
pub(in crate::attach) use windows::{
    close_view, kill_window, last_window, move_window, next_window, previous_window, rename_window,
    reopen_views, select_window,
};
pub(in crate::attach) use worktree::new_worktree;

/// Everything a handler may read or change for one action. `panes` is lent
/// apart from `ctx` because the driver lends it mutably beside it.
pub(in crate::attach) struct ActionCall<'a, 'c> {
    pub(super) resolved: &'a phux_config::keybind::ResolvedAction,
    pub(super) ctx: &'a mut DispatchCtx<'c>,
    pub(super) focused: Option<&'a ResourceId>,
    pub(super) panes: &'a HashMap<ResourceId, PaneSlot>,
    pub(super) effects: &'a mut ActionEffects,
}

/// A registry row's handler.
pub(in crate::attach) type ActionHandler = fn(ActionCall<'_, '_>);

/// Dispatch a resolved action through the handler its registry row names.
/// Sync by design; the caller does the frame I/O, so a send failure never
/// leaves layout state half-mutated.
pub(super) fn run_action(
    resolved: &phux_config::keybind::ResolvedAction,
    ctx: &mut DispatchCtx<'_>,
    focused: Option<&ResourceId>,
    panes: &HashMap<ResourceId, PaneSlot>,
) -> ActionEffects {
    tracing::info!(action = %resolved.action, "input: running resolved action");
    let mut effects = ActionEffects::default();
    let Some(spec) = crate::attach::action_registry::find(&resolved.action) else {
        tracing::debug!(action = %resolved.action, "unhandled resolved action");
        return effects;
    };
    // Handlers read the canonical name, even for one built from an older
    // name outside config parsing (an old palette history).
    let canonical;
    let resolved = if resolved.action == spec.name {
        resolved
    } else {
        canonical = phux_config::keybind::ResolvedAction {
            action: spec.name.to_owned(),
            args: resolved.args.clone(),
        };
        &canonical
    };
    // The user moved on from a pane still opening; opening one holds anew.
    ctx.hold_typing(false);
    (spec.run)(ActionCall {
        resolved,
        ctx,
        focused,
        panes,
        effects: &mut effects,
    });
    ctx.geometry.reconcile(ctx.workspace);
    ctx.plugin_sessions
        .observe_legacy_presentation(ctx.workspace, panes);
    if effects.set_metadata {
        super::DragGrab::retire_divider(ctx.drag);
    }
    effects
}

/// Ask a satellite spawn to bind to the satellite's instance
/// token, so a stranded pane can later be killed conditionally; local
/// spawns are unchanged.
fn bind_satellite_spawn(frame: &mut FrameKind) {
    if matches!(
        frame,
        FrameKind::SpawnResource {
            satellite: Some(_),
            ..
        }
    ) {
        phux_client::conditional_kill::request_binding(frame);
    }
}

/// `ATTACH_RESOURCE` for an existing pane.
fn attach_frame(request_id: u32, terminal_id: ResourceId) -> FrameKind {
    FrameKind::Command {
        request_id,
        command: Command::attach_terminal(
            terminal_id,
            crate::attach::attach_role::pane_attach_role(),
        ),
    }
}

/// Switch to window `index` and focus `target` in it (per-client).
fn focus_in_window(
    ctx: &mut DispatchCtx<'_>,
    effects: &mut ActionEffects,
    index: usize,
    target: ResourceId,
) {
    switch_window(ctx, effects, |workspace| {
        workspace.show_tab(&target);
        workspace.select(index);
    });
    if let Some(layout) = ctx.workspace.active_group_mut() {
        layout.focus = Some(target.clone());
    }
    effects.layout_mutated = true;
    effects.set_focus = Some(target);
}

/// Whether an attach adopting `target` into a window is already parked.
fn attach_in_flight(pending: &HashMap<u32, PendingWindow>, target: &ResourceId) -> bool {
    pending
        .values()
        .any(|window| window.adopt.as_ref().map(Adopt::pane) == Some(target))
}

/// The focused pane's host and directory, with an explicit `cwd` or `host`
/// argument overriding the matching field.
fn spawn_place(
    resolved: &phux_config::keybind::ResolvedAction,
    focused: Option<&ResourceId>,
    panes: &HashMap<ResourceId, PaneSlot>,
) -> phux_client_core::organization::Place {
    let focused_place = phux_client_core::organization::Place {
        host: focused
            .and_then(ResourceId::host)
            .map(|host| host.as_str().to_owned()),
        directory: focused
            .and_then(|id| panes.get(id))
            .and_then(|slot| slot.cwd.clone()),
    };
    let source = if str_arg(resolved, "cwd").is_none() && str_arg(resolved, "host").is_none() {
        phux_client_core::organization::PlaceSource::Focused
    } else {
        phux_client_core::organization::PlaceSource::Explicit {
            host: str_arg(resolved, "host"),
            directory: str_arg(resolved, "cwd"),
        }
    };
    phux_client_core::organization::place_for(Some(&focused_place), source)
}

/// `enter-mode { name, once? }`: make `name` the active key mode. Bells when
/// no such mode exists.
pub(in crate::attach) fn enter_mode(
    ActionCall {
        resolved,
        ctx,
        effects,
        ..
    }: ActionCall<'_, '_>,
) {
    let once = resolved
        .args
        .get("once")
        .and_then(toml::Value::as_bool)
        .unwrap_or(false);
    let entered =
        str_arg(resolved, "name").is_some_and(|name| ctx.resolver.enter_mode(&name, once));
    if entered {
        tracing::debug!(args = ?resolved.args, "key mode entered");
    } else {
        tracing::warn!(args = ?resolved.args, "enter-mode names no key mode");
        effects.bell = true;
    }
}

/// `exit-mode`: leave the active key mode; a no-op outside one.
pub(in crate::attach) fn exit_mode(ActionCall { ctx, .. }: ActionCall<'_, '_>) {
    if ctx.resolver.exit_mode() {
        tracing::debug!("key mode left");
    }
}
