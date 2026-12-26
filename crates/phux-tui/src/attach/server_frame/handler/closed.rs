//! `RESOURCE_CLOSED`: fold a dead pane out of the arrangement and the session.

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{DetachReason, ErrorCode, FrameKind, SessionLifetime};

use super::spawned::close_floating;
use super::{FrameCtx, FrameOutcome, pane_label};
use crate::attach::actions::fold_out;
use crate::attach::outcome::{AttachEnd, describe_exit};
use crate::attach::pane_state::{EarlyExit, ExitMark};
use crate::attach::session_mirror::unarranged_members;
use crate::render::chrome::status_bar::Notice;

/// A Terminal closed: fold its leaf out and drop its slot.
pub(super) fn handle_terminal_closed<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    frame: FrameKind,
) -> FrameOutcome {
    let FrameKind::ResourceClosed {
        terminal_id,
        exit_status,
        reason,
        signal,
    } = frame
    else {
        return FrameOutcome::default();
    };
    let terminal_id = &terminal_id;
    tracing::info!(
        terminal = ?terminal_id,
        exit_status = ?exit_status,
        ?signal,
        ?reason,
        "ResourceClosed",
    );
    // Drain the expectation unconditionally, so a later spontaneous death of a
    // reused id still notifies.
    let expected = ctx.expected_closes.remove(terminal_id);
    note_early_close(ctx, terminal_id, exit_status, signal);
    if let Some(outcome) = close_floating(ctx, terminal_id) {
        ctx.members.remove(terminal_id);
        return outcome;
    }
    // A non-Terminal resource has no slot; only a placeholder leaf, if any,
    // folds out, with no pane-exit notice.
    if ctx.is_non_terminal(terminal_id) {
        if ctx.workspace.group_of(terminal_id).is_some() {
            return fold_dead_resource(ctx, terminal_id, None, Vec::new());
        }
        return FrameOutcome {
            chrome_dirty: true,
            ..FrameOutcome::default()
        };
    }
    fold_dead_resource(
        ctx,
        terminal_id,
        exit_status,
        pane_exit_notices(terminal_id, exit_status, expected),
    )
}

/// A terminal in no window closed while an overlay's spawn reply is out: it may
/// be that overlay's, and the reply must not open a box nothing will end.
/// An exit already seen says more than the close.
fn note_early_close<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    terminal_id: &ResourceId,
    status: Option<i32>,
    signal: Option<i32>,
) {
    if ctx.pending_floating.is_empty() || ctx.workspace.group_of(terminal_id).is_some() {
        return;
    }
    let seen = ctx.panes.get(terminal_id).and_then(|slot| slot.exited);
    let seen = seen.or_else(|| ctx.early_exits.get(terminal_id).map(|end| end.mark));
    let mark = seen.unwrap_or(ExitMark { status, signal });
    ctx.early_exits
        .insert(terminal_id.clone(), EarlyExit { mark, closed: true });
}

/// Fold a Terminal that no longer exists out of this client's projection
/// (slot, leaf, emptied window, focus). Shared by `RESOURCE_CLOSED` and
/// [`fold_missing_resource`].
fn fold_dead_resource<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    terminal_id: &ResourceId,
    exit_status: Option<i32>,
    notices: Vec<Notice>,
) -> FrameOutcome {
    // Drop the slot even for unknown leaves.
    ctx.panes.remove(terminal_id);
    let was_member = ctx.members.remove(terminal_id);
    // Find the window holding this leaf (panes can live in any
    // window, not just the active one) and fold it out there.
    if ctx.workspace.group_of(terminal_id).is_none() {
        // An unarranged member ended while nothing is arranged: the
        // "not arranged" count moved, and the session may have ended with it.
        if was_member && ctx.workspace.groups.is_empty() {
            return arrangement_empty(ctx, exit_status, notices, false);
        }
        return FrameOutcome::default();
    }
    if let Err(err) = fold_out(ctx.workspace, terminal_id, ctx.focus_trail) {
        // Raced away between lookup and fold; the slot is gone already.
        tracing::debug!(
            error = %err,
            terminal = ?terminal_id,
            "the layout could not fold the closed pane",
        );
        return FrameOutcome::default();
    }
    // The fold may have emptied the window; drop any such
    // windows and keep `active` valid.
    ctx.workspace.prune_empty_groups();
    if ctx.workspace.groups.is_empty() {
        return arrangement_empty(ctx, exit_status, notices, true);
    }
    // Re-anchor focus onto the (possibly new) active window.
    *ctx.focused_resource = ctx.workspace.active_group().and_then(|ls| ls.focus.clone());
    FrameOutcome {
        layout_replaced: true,
        emit_set_metadata: true,
        // The survivor's Rect grew; tell the
        // server so its PTY winsize grows too.
        reflow_panes: true,
        notices,
        ..FrameOutcome::default()
    }
}

/// A command was refused with `TERMINAL_NOT_FOUND`: fold the stale leaf out
/// (a pane orphaned by a server restart can be closed no other way).
fn fold_missing_resource<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    terminal_id: &ResourceId,
) -> FrameOutcome {
    tracing::info!(
        terminal = ?terminal_id,
        "server refused a command naming this resource as not found; folding the stale leaf out",
    );
    let expected = ctx.expected_closes.remove(terminal_id);
    let notices = if expected {
        Vec::new()
    } else {
        vec![Notice::warn(format!(
            "{}: gone (the server no longer has this pane)",
            pane_label(terminal_id),
        ))]
    };
    fold_dead_resource(ctx, terminal_id, None, notices)
}

/// Drain a correlated reply's resource op; `Some` ⇒ it was
/// `TERMINAL_NOT_FOUND` and the leaf was folded out.
pub(super) fn resolve_resource_op<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    request_id: u32,
    code: Option<ErrorCode>,
) -> Option<FrameOutcome> {
    let terminal_id = ctx.pending_resource_ops.remove(&request_id)?;
    if code == Some(ErrorCode::TerminalNotFound) {
        return Some(fold_missing_resource(ctx, &terminal_id));
    }
    // Refused: the pane stays, and its end would be news again.
    if code.is_some() {
        ctx.expected_closes.remove(&terminal_id);
    }
    None
}

/// A resource close left nothing arranged (R15): detach only when the
/// session itself ends, else paint the empty state. `emptied` means this
/// close folded the last leaf.
fn arrangement_empty<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    exit_status: Option<i32>,
    notices: Vec<Notice>,
    emptied: bool,
) -> FrameOutcome {
    let running = unarranged_members(ctx.members, ctx.workspace, ctx.panes).len();
    if running == 0 && *ctx.lifetime == SessionLifetime::Ephemeral {
        tracing::info!("the ephemeral session's last terminal closed; detaching");
        return FrameOutcome {
            exit: true,
            // Carry the status so the CLI can explain the exit.
            exit_reason: Some(AttachEnd::LastPaneClosed { exit_status }),
            ..FrameOutcome::default()
        };
    }
    tracing::info!(running, "nothing is arranged; staying attached");
    *ctx.focused_resource = None;
    *ctx.zoomed = None;
    FrameOutcome {
        layout_replaced: true,
        // A persistent session with nothing left drops its dead layout;
        // one whose members still run keeps an empty arrangement.
        clear_layout: emptied && running == 0,
        emit_set_metadata: emptied && running > 0,
        notices,
        ..FrameOutcome::default()
    }
}

/// The attached session was deleted (R15): detach, as `SessionKilled` would.
/// For an ephemeral session the trailing `RESOURCE_CLOSED` and `DETACHED`
/// end the attach first, so the teardown line names the last pane's exit.
pub(super) fn session_deleted(lifetime: SessionLifetime) -> FrameOutcome {
    if lifetime == SessionLifetime::Ephemeral {
        tracing::info!(
            "the attached ephemeral session was deleted; awaiting its last close or detach"
        );
        return FrameOutcome::default();
    }
    tracing::info!("the attached session was deleted; detaching");
    FrameOutcome {
        exit: true,
        exit_reason: Some(AttachEnd::Detached {
            reason: Some(DetachReason::SessionKilled),
        }),
        ..FrameOutcome::default()
    }
}

/// A Warn notice naming a dead survivor pane, except for a clean exit 0 or a
/// close this client requested.
fn pane_exit_notices(
    terminal_id: &ResourceId,
    exit_status: Option<i32>,
    expected: bool,
) -> Vec<Notice> {
    if expected || exit_status == Some(0) {
        return Vec::new();
    }
    vec![Notice::warn(format!(
        "{}: {}",
        pane_label(terminal_id),
        describe_exit(exit_status),
    ))]
}
