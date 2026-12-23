//! Resolved-action side effects: `ActionEffects`, the chord consumer,
//! the effect applier, and the `ReattachTarget` vocabulary.

use std::collections::HashMap;

use phux_protocol::ResourceId;
use phux_protocol::wire::frame::FrameKind;

use crate::attach::actions;
use crate::attach::connection::Connection;
use crate::attach::focus::FocusHistory;
use crate::attach::outcome::AttachError;
use crate::attach::pane_state::PaneSlot;
use crate::layout::ArrangementDoc;

use super::ctx::DispatchCtx;

mod send;
mod types;

use send::{
    record_reattach_request, send_command_frames, send_detach, send_directory_request,
    send_kill_frames, send_parked_spawns, send_session_rename, start_job,
};
pub(in crate::attach) use types::PendingSessionRename;
pub use types::ReattachTarget;
pub(super) use types::{ActionEffects, AskReply, PaneMoveIntent};

/// Result of feeding a key event through the resolver.
pub(in crate::attach) enum ChordOutcome {
    /// Chord extended a partial sequence; absorb and wait.
    Partial,
    /// Chord completed a binding; effects follow.
    Resolved(phux_config::keybind::ResolvedAction),
    /// An exclusive key mode ate a key it does not bind.
    Swallowed,
}

/// Feed a key press to the resolver (releases and repeats are ignored, so
/// held keys do not re-fire). `None` on no match.
pub(in crate::attach) fn consume_chord(
    ctx: &mut DispatchCtx<'_>,
    key_event: &phux_protocol::input::key::KeyEvent,
) -> Option<ChordOutcome> {
    use phux_protocol::input::key::{KeyAction, ModSet};
    let resolver = &mut *ctx.resolver;
    if !matches!(key_event.action, KeyAction::Press) {
        return None;
    }
    let chord = phux_config::keybind::KeyChord {
        // A kitty-mode host reports Caps/Num Lock on `CSI u` keys (Ctrl+A is
        // `CSI 97;69u` with Caps Lock on); bindings name held modifiers only.
        modifiers: key_event.mods - (ModSet::CAPS_LOCK | ModSet::NUM_LOCK),
        key: key_event.key,
    };
    match resolver.feed(chord) {
        phux_config::keybind::Feed::NoMatch => None,
        phux_config::keybind::Feed::Partial => {
            // Mid-chord: the user is partway through a multi-chord binding.
            // Debug (not info) — chord progress is finer-grained than the
            // resolved-action lifecycle event in `run_action`.
            tracing::debug!("chord: partial match, awaiting next chord");
            Some(ChordOutcome::Partial)
        }
        phux_config::keybind::Feed::Resolved(r) => {
            tracing::debug!(action = %r.action, "chord: resolved to action");
            Some(ChordOutcome::Resolved(r))
        }
        phux_config::keybind::Feed::Swallowed => {
            tracing::debug!("chord: swallowed by an exclusive key mode");
            Some(ChordOutcome::Swallowed)
        }
    }
}

/// Apply a resolved action's side effects, shared by keybindings and overlay
/// commits. The applier order is observable, and is the one thing this
/// function encodes. Returns `true` if the layout changed.
pub(super) async fn apply_action_effects<W: crate::attach::RenderSink>(
    effects: ActionEffects,
    out: &mut W,
    conn: &mut Connection,
    ctx: &mut DispatchCtx<'_>,
    focused_resource: &mut Option<ResourceId>,
    panes: &HashMap<ResourceId, PaneSlot>,
) -> Result<bool, AttachError> {
    let mut layout_changed = effects.layout_mutated;
    if effects.extension_health {
        crate::attach::plugin_catalog::show_diagnostics(ctx, conn);
    }
    apply_zoom_toggle(effects.toggle_zoom, ctx.zoomed, focused_resource.as_ref());
    apply_sidebar_toggle(effects.toggle_sidebar, ctx.sidebar_enabled);
    apply_focus_effect(effects.set_focus, &mut ctx.focus_history, focused_resource);
    if effects.set_metadata {
        broadcast_layout(ctx);
    }
    write_local_output(out, effects.bell, effects.clipboard);
    send_detach(effects.detach, conn, ctx.detach_pending).await?;
    send_spawn_requests(
        effects.spawn_terminal,
        effects.spawn_window,
        effects.spawn_floating,
        conn,
        ctx,
    )
    .await?;
    send_directory_request(effects.list_directory, conn, ctx.pending_directory).await?;
    send_path_query(effects.query_path, conn, ctx.pending_path).await?;
    send_path_insert(effects.insert_path, out, conn, ctx).await?;
    if let Some((target, events)) = effects.type_input
        && conn.can_route_terminal(&target)
    {
        for event in events {
            conn.send(&event.into_frame(target.clone())).await?;
        }
    }
    send_kill_frames(
        effects.kill_frames,
        effects.expected_closes,
        effects.kill_requests,
        conn,
        ctx.expected_closes,
        ctx.pending_kills,
    )
    .await?;
    send_command_frames(effects.command_frames, conn).await?;
    layout_changed |= Box::pin(apply_pane_move(
        effects.move_pane,
        ctx,
        focused_resource,
        panes,
    ))
    .await;
    super::session_management::apply(effects.session_management, ctx).await;
    super::tab_lock::apply(effects.tab_lock, ctx).await;
    super::approvals::apply(effects.approval, ctx).await;
    start_job(effects.job, ctx);
    queue_driver_requests(
        effects.reload_config,
        effects.switch_host,
        effects.toggle_project,
        effects.agents_filter,
        ctx,
    );
    // Every switch (the picker, the fleet, `switch-session`, a jump) leaves
    // this session: remember it here, once, for `last-session`.
    if effects.reattach.is_some() {
        let current = ctx.session_name.to_owned();
        ctx.focus_history.remember_session(&current);
    }
    record_reattach_request(
        effects.reattach,
        ctx.switch_request,
        ctx.session_name,
        ctx.peers.focused_session,
    );
    send_session_rename(effects.rename_session, conn, ctx).await?;
    Ok(layout_changed)
}

fn write_local_output<W: crate::attach::RenderSink>(
    out: &mut W,
    bell: bool,
    clipboard: Option<String>,
) {
    if bell {
        let _ = actions::write_bell(out);
    }
    if let Some(text) = clipboard {
        let _ = out.write_all(&crate::attach::copy::osc52_set_clipboard(&text));
        let _ = out.flush();
    }
}

async fn send_spawn_requests(
    terminal: Option<(u32, actions::PendingSplit, FrameKind)>,
    window: Option<(u32, actions::PendingWindow, FrameKind)>,
    floating: Option<(u32, String, FrameKind)>,
    conn: &mut Connection,
    ctx: &mut DispatchCtx<'_>,
) -> Result<(), AttachError> {
    send_parked_spawns(
        terminal,
        window,
        conn,
        ctx.pending_splits,
        ctx.pending_windows,
    )
    .await?;
    if let Some((request_id, title, frame)) = floating {
        // Parked before sending: the reply can race back before the send returns.
        ctx.pending_floating.insert(request_id, title);
        conn.send(&frame).await?;
    }
    Ok(())
}

async fn send_path_query(
    query: Option<(crate::attach::path_picker::PendingPath, FrameKind)>,
    conn: &mut Connection,
    pending_path: &mut Option<crate::attach::path_picker::PendingPath>,
) -> Result<(), AttachError> {
    if let Some((pending, frame)) = query {
        *pending_path = Some(pending);
        conn.send(&frame).await?;
    }
    Ok(())
}

/// Leave driver-owned configuration and navigation changes for after this batch.
fn queue_driver_requests(
    reload: bool,
    host: Option<(String, String)>,
    project: Option<String>,
    filter: Option<crate::render::chrome::sidebar::FilterRequest>,
    ctx: &mut DispatchCtx<'_>,
) {
    if reload {
        *ctx.reload_request = true;
    }
    if host.is_some() {
        *ctx.host_switch_request = host;
    }
    if project.is_some() {
        *ctx.project_toggle_request = project;
    }
    if filter.is_some() {
        *ctx.agents_filter_request = filter;
    }
}

/// Paste a picked path into its target pane as untrusted input, never a
/// shell command or an Enter key. A placeholder leaf takes no paste, and a
/// Terminal with no stream yet cannot carry one: bell instead of failing
/// the send.
async fn send_path_insert<W: crate::attach::RenderSink>(
    insert: Option<(ResourceId, String)>,
    out: &mut W,
    conn: &mut Connection,
    ctx: &DispatchCtx<'_>,
) -> Result<(), AttachError> {
    let Some((target, text)) = insert else {
        return Ok(());
    };
    if ctx.is_surface_leaf(&target) || !conn.can_route_terminal(&target) {
        let _ = actions::write_bell(out);
        return Ok(());
    }
    let paste = phux_protocol::input::paste::PasteEvent {
        data: text.into_bytes(),
        trust: phux_protocol::input::paste::PasteTrust::Untrusted,
    };
    conn.send(&phux_protocol::input::InputEvent::Paste(paste).into_frame(target))
        .await
}

/// Execute a picker-committed pane move on a dedicated control connection:
/// the attach connection's correlated helpers would consume interleaved pane
/// output, and a failure stays a toast instead of ending the attach.
async fn apply_pane_move(
    intent: Option<PaneMoveIntent>,
    ctx: &mut DispatchCtx<'_>,
    focused_resource: &mut Option<ResourceId>,
    panes: &HashMap<ResourceId, PaneSlot>,
) -> bool {
    let Some(intent) = intent else {
        return false;
    };
    let result = async {
        let dial = ctx.control_dial.ok_or_else(|| {
            AttachError::Protocol("pane move has no dedicated control dial".to_owned())
        })?;
        let mut conn = Connection::connect_dial(dial).await?;
        phux_client::pane_move::move_pane(
            &mut conn,
            intent.source.clone(),
            intent.target,
            intent.dir,
            intent.ratio,
        )
        .await
        .map_err(|error| AttachError::Protocol(error.to_string()))
    }
    .await;

    match result {
        Ok(outcome) if outcome.cross_session => {
            let Some((window, pane)) =
                pane_coordinates(&outcome.destination_workspace, &intent.source)
            else {
                push_move_failure(
                    ctx,
                    "the move committed, but the destination layout no longer contains the pane",
                );
                return false;
            };
            *ctx.switch_request = Some(ReattachTarget::Existing {
                name: outcome.destination_session_name,
                id: None,
                window: Some(window),
                pane: Some(pane),
                resource: Some(intent.source),
            });
            true
        }
        Ok(outcome) => {
            for window in rearranged(ctx.workspace, &outcome.destination_workspace) {
                if !ctx.sizing_owed.contains(&window) {
                    ctx.sizing_owed.push(window);
                }
            }
            *ctx.workspace = outcome.destination_workspace;
            ctx.geometry.reconcile(ctx.workspace);
            super::DragGrab::retire_divider(ctx.drag);
            ctx.plugin_sessions
                .observe_legacy_presentation(ctx.workspace, panes);
            *ctx.zoomed = None;
            apply_focus_effect(
                Some(intent.source),
                &mut ctx.focus_history,
                focused_resource,
            );
            true
        }
        Err(error) => {
            tracing::warn!(error = %error, "move-pane failed");
            push_move_failure(ctx, &error.to_string());
            false
        }
    }
}

/// The windows of `after` whose panes stand otherwise than in `before`.
fn rearranged(before: &ArrangementDoc, after: &ArrangementDoc) -> Vec<[u8; 16]> {
    let tree = |window: &[u8; 16]| {
        let found = before.groups.iter().find(|group| &group.id == window);
        found.and_then(|group| group.state.tree.as_ref())
    };
    (after.groups.iter())
        .filter(|group| group.state.tree.as_ref() != tree(&group.id))
        .map(|group| group.id)
        .collect()
}

fn pane_coordinates(workspace: &ArrangementDoc, target: &ResourceId) -> Option<(usize, usize)> {
    workspace
        .groups
        .iter()
        .enumerate()
        .find_map(|(window, item)| {
            let tree = item.state.tree.as_ref()?;
            crate::layout::leaves(tree)
                .iter()
                .position(|pane| pane == target)
                .map(|pane| (window, pane))
        })
}

fn push_move_failure(ctx: &mut DispatchCtx<'_>, message: &str) {
    ctx.overlays
        .push(Box::new(crate::render::overlay::ToastOverlay::new(
            "Pane move failed",
            vec![message.to_owned()],
            ctx.theme,
        )));
}

/// Flip pane-zoom. Un-zoom if zoomed; otherwise zoom the
/// focused pane. `run_action` already gated single-pane windows.
fn apply_zoom_toggle(
    toggle: bool,
    zoomed: &mut Option<ResourceId>,
    focused_resource: Option<&ResourceId>,
) {
    if !toggle {
        return;
    }
    *zoomed = if zoomed.is_some() {
        None
    } else {
        focused_resource.cloned()
    };
}

/// Flip the window-sidebar on/off state. The driver re-folds
/// `sidebar_enabled` into the per-frame reservation after dispatch, so
/// the `layout_mutated` repaint tiles into the new content rect.
const fn apply_sidebar_toggle(toggle: bool, sidebar_enabled: &mut bool) {
    if toggle {
        *sidebar_enabled = !*sidebar_enabled;
    }
}

/// Move the driver's focus when the action asked for it.
fn apply_focus_effect(
    set_focus: Option<ResourceId>,
    focus_history: &mut FocusHistory,
    focused_resource: &mut Option<ResourceId>,
) {
    if let Some(target) = set_focus {
        focus_history.transition(focused_resource, Some(target));
    }
}

/// Owe the driver a write of the workspace as the session's arrangement
/// record after the batch, once the initial shared read has landed.
pub(super) fn broadcast_layout(ctx: &mut DispatchCtx<'_>) {
    if ctx.layout_read_complete {
        *ctx.arrangement_write_owed = true;
    } else {
        tracing::info!(
            reason = "layout read fence",
            groups = ctx.workspace.groups.len(),
            "arrangement save skipped"
        );
    }
}
