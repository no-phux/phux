//! Detach, directory listings, and metadata values and broadcasts.

use phux_client::agent_meta::{
    RESOURCE_AGENT_KEY, RESOURCE_ASKED_KEY, RESOURCE_PANE_OCCUPANT_KEY, parse_pane_occupant,
};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{CONFIG_RELOAD_KEY, DetachReason, Scope};

use super::spawned::window_holding_pane;
use super::{FrameCtx, FrameOutcome, note_agent_change};
use crate::attach::outcome::AttachEnd;

/// `DETACHED` is the one ending a consumer acts on; carry its reason. The
/// message is diagnostic only.
pub(super) fn handle_detached(reason: Option<DetachReason>, message: &str) -> FrameOutcome {
    tracing::info!(?reason, %message, "DETACHED");
    FrameOutcome {
        exit: true,
        exit_reason: Some(AttachEnd::Detached { reason }),
        ..FrameOutcome::default()
    }
}

/// A `go-to-directory` reply, handed up to the driver to match.
pub(super) fn directory_listing_outcome(
    request_id: u32,
    result: phux_protocol::wire::frame::DirectoryListingResult,
) -> FrameOutcome {
    FrameOutcome {
        directory_listing: Some((request_id, result)),
        ..FrameOutcome::default()
    }
}

/// A correlated per-Terminal metadata GET reply; `value: None` (key absent)
/// clears any stale record.
pub(super) fn handle_metadata_value<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    request_id: u32,
    value: Option<&[u8]>,
) -> FrameOutcome {
    if let Some(terminal) = ctx.agent_meta.asked_pending.remove(&request_id) {
        return apply_asked_flag(ctx, terminal, value);
    }
    if let Some(terminal) = ctx.agent_meta.occupant_pending.remove(&request_id) {
        return apply_occupant(ctx, &terminal, value);
    }
    if let Some(terminal) = ctx.agent_meta.pending.remove(&request_id) {
        let changed = ctx.agent_meta.apply(&terminal, value);
        if changed {
            note_agent_change(ctx.panes, ctx.focused_resource.as_ref(), &terminal);
        }
        return FrameOutcome {
            agent_meta_changed: changed,
            agent_meta_terminal: Some(terminal),
            ..FrameOutcome::default()
        };
    }
    tracing::debug!(
        request_id,
        "dropping MetadataValue with no matching pending request"
    );
    FrameOutcome::default()
}

/// A pending metadata GET answered with a correlated `ERROR`: the request
/// settles and nothing is replaced.
pub(super) fn metadata_error_outcome<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    request_id: u32,
) -> Option<FrameOutcome> {
    (ctx.agent_meta.asked_pending.remove(&request_id).is_some()
        || ctx
            .agent_meta
            .occupant_pending
            .remove(&request_id)
            .is_some()
        || ctx.agent_meta.pending.remove(&request_id).is_some())
    .then(FrameOutcome::default)
}

/// The pane's foreground, program-set icon and background work from its
/// `phux.pane-occupant/v1` record: they name the window, so a change
/// repaints the chrome.
fn apply_occupant<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    terminal: &ResourceId,
    value: Option<&[u8]>,
) -> FrameOutcome {
    let (foreground, icon, background) = value
        .and_then(parse_pane_occupant)
        .map_or((None, None, false), |record| {
            (Some(record.foreground), record.icon, record.background)
        });
    let Some(slot) = ctx.panes.get_mut(terminal) else {
        return FrameOutcome::default();
    };
    let changed =
        slot.foreground != foreground || slot.program_icon != icon || slot.background != background;
    slot.foreground = foreground;
    slot.program_icon = icon;
    slot.background = background;
    FrameOutcome {
        chrome_dirty: changed,
        ..FrameOutcome::default()
    }
}

/// A subscribed metadata key changed: a pane's agent, note, asked or
/// occupant record, or one of the global doorbells.
pub(super) fn handle_metadata_changed<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    scope: &Scope,
    key: &str,
    value: Option<Vec<u8>>,
) -> FrameOutcome {
    if key == RESOURCE_AGENT_KEY {
        return apply_agent_broadcast(ctx, scope, value);
    }
    if key == phux_protocol::wire::frame::RESOURCE_NOTE_KEY {
        return note_outcome(scope, value.as_deref());
    }
    if key == RESOURCE_ASKED_KEY {
        let Scope::Resource(terminal) = scope else {
            return FrameOutcome::default();
        };
        return apply_asked_flag(ctx, terminal.clone(), value.as_deref());
    }
    if key == RESOURCE_PANE_OCCUPANT_KEY {
        let Scope::Resource(terminal) = scope else {
            return FrameOutcome::default();
        };
        return apply_occupant(ctx, terminal, value.as_deref());
    }
    if !matches!(scope, Scope::Global) {
        return FrameOutcome::default();
    }
    // The config-reload doorbell; the value is a nonce, a tombstone is not a
    // request.
    if key == CONFIG_RELOAD_KEY {
        return FrameOutcome {
            config_reload: value.is_some(),
            ..FrameOutcome::default()
        };
    }
    if key == phux_protocol::wire::frame::SESSION_PROJECT_KEY {
        return crate::attach::server_frame::outcome::project_tag_outcome(value.as_deref());
    }
    if key == phux_client::session_order::SESSION_ORDER_KEY {
        return FrameOutcome {
            session_order: Some(phux_client::session_order::decode(value.as_deref())),
            ..FrameOutcome::default()
        };
    }
    FrameOutcome::default()
}

/// `phux.agent.asked/v1` is `1` while an ask is pending. A
/// workspace pane stores it on `PaneSlot::attention`; anything else is a
/// foreign attention change.
fn apply_asked_flag<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    terminal: ResourceId,
    value: Option<&[u8]>,
) -> FrameOutcome {
    let asked = value == Some(b"1");
    let in_workspace = window_holding_pane(ctx.workspace, &terminal).is_some();
    let chrome_dirty = in_workspace
        && ctx.panes.get_mut(&terminal).is_some_and(|slot| {
            if asked {
                slot.raise_attention()
            } else {
                std::mem::take(&mut slot.attention)
            }
        });
    if in_workspace {
        return FrameOutcome {
            chrome_dirty,
            ..FrameOutcome::default()
        };
    }
    if asked {
        FrameOutcome {
            foreign_attention: Some(terminal),
            ..FrameOutcome::default()
        }
    } else {
        FrameOutcome {
            foreign_attention_clear: Some(terminal),
            ..FrameOutcome::default()
        }
    }
}

fn apply_agent_broadcast<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    scope: &Scope,
    value: Option<Vec<u8>>,
) -> FrameOutcome {
    let Scope::Resource(terminal) = scope else {
        return FrameOutcome::default();
    };
    // A mirror slot can come from the server-wide graph; only workspace
    // membership makes this agent local.
    if window_holding_pane(ctx.workspace, terminal).is_none() {
        return FrameOutcome {
            foreign_agent: Some((terminal.clone(), value)),
            ..FrameOutcome::default()
        };
    }
    let changed = ctx.agent_meta.apply(terminal, value.as_deref());
    if changed {
        note_agent_change(ctx.panes, ctx.focused_resource.as_ref(), terminal);
    }
    FrameOutcome {
        agent_meta_changed: changed,
        agent_meta_terminal: Some(terminal.clone()),
        ..FrameOutcome::default()
    }
}

/// A program posted a note for a pane (`phux notify`): toast it, naming the
/// pane under the note's own words.
fn note_outcome(scope: &Scope, value: Option<&[u8]>) -> FrameOutcome {
    let (Scope::Resource(terminal), Some(note)) =
        (scope, value.and_then(phux_client_core::note::parse_note))
    else {
        return FrameOutcome::default();
    };
    let selector = phux_client::selector::format_terminal_id(terminal);
    let note_alert = (note.level != phux_client_core::note::NoteLevel::Info).then(|| {
        let alert = crate::attach::notify::Note {
            title: format!("{selector}: {}", note.title),
            body: note.body.clone().unwrap_or_default(),
        };
        (terminal.clone(), alert)
    });
    let lines = note
        .body
        .into_iter()
        .chain([format!("from {selector}")])
        .collect();
    FrameOutcome {
        note: Some(crate::attach::jobs::Toast::lines(note.title, lines)),
        note_alert,
        ..FrameOutcome::default()
    }
}
