//! Detach, directory listings, and metadata values and broadcasts.

use phux_client::agent_meta::{
    RESOURCE_AGENT_KEY, RESOURCE_ASKED_KEY, RESOURCE_PANE_OCCUPANT_KEY, parse_pane_occupant,
};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{CONFIG_RELOAD_KEY, DetachReason, RESOURCE_SIZED_BY_KEY, Scope};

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
    if let Some(terminal) = ctx.agent_meta.sized_by_pending.remove(&request_id) {
        return apply_sized_by(ctx, &terminal, value);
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
        || ctx
            .agent_meta
            .sized_by_pending
            .remove(&request_id)
            .is_some()
        || ctx.agent_meta.pending.remove(&request_id).is_some())
    .then(FrameOutcome::default)
}

/// A pane's `phux.sized-by/v1` record: while another client sized it, its
/// letterbox margin says who and how to take the size back.
fn apply_sized_by<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    terminal: &ResourceId,
    value: Option<&[u8]>,
) -> FrameOutcome {
    let note = value.and_then(|bytes| sized_by_note(bytes, ctx.agent_meta.own_client));
    let Some(slot) = ctx.panes.get_mut(terminal) else {
        return FrameOutcome::default();
    };
    FrameOutcome {
        panes_dirty: slot.renderer.set_letterbox_note(note),
        ..FrameOutcome::default()
    }
}

/// "Sized by NAME's phone · Lock view size takes it back"; `None` when the
/// record names this client or does not parse.
fn sized_by_note(bytes: &[u8], own: Option<phux_protocol::ids::ClientId>) -> Option<String> {
    let record: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let client = record["client"].as_u64()?;
    if own.is_some_and(|own| u64::from(own.get()) == client) {
        return None;
    }
    // `phux-rune/1.2.0` reads as `phux-rune`.
    let name = record["client_name"]
        .as_str()
        .map(|name| name.rsplit_once('/').map_or(name, |(app, _)| app));
    let device = record["platform"].as_str().map(|word| match word {
        "ios" | "android" => "phone",
        "ipados" => "tablet",
        "macos" => "Mac",
        "windows" => "PC",
        "linux" => "Linux machine",
        "web" => "browser",
        other => other,
    });
    let who = match (name, device) {
        (Some(name), Some(device)) => format!("{name}'s {device}"),
        (Some(name), None) => name.to_owned(),
        (None, Some(device)) => format!("a {device}"),
        (None, None) => "another client".to_owned(),
    };
    Some(format!("Sized by {who} · Lock view size takes it back"))
}

/// The pane's foreground, program-set icon and background work from its
/// `phux.pane-occupant/v1` record: they name the window, so a change
/// repaints the chrome.
fn apply_occupant<W: crate::attach::RenderSink>(
    ctx: &mut FrameCtx<'_, W>,
    terminal: &ResourceId,
    value: Option<&[u8]>,
) -> FrameOutcome {
    let (foreground, icon, background, asker_gone) =
        value
            .and_then(parse_pane_occupant)
            .map_or((None, None, false, false), |record| {
                let asker_gone = record.asker_gone();
                (
                    Some(record.foreground),
                    record.icon,
                    record.background,
                    asker_gone,
                )
            });
    let Some(slot) = ctx.panes.get_mut(terminal) else {
        return FrameOutcome::default();
    };
    slot.asker_gone = asker_gone;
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
    if key == RESOURCE_SIZED_BY_KEY {
        let Scope::Resource(terminal) = scope else {
            return FrameOutcome::default();
        };
        return apply_sized_by(ctx, terminal, value.as_deref());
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
                slot.ask = None;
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
    let note_alert = note.alerts().then(|| {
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

#[cfg(test)]
mod tests {
    use phux_protocol::ids::ClientId;

    use super::sized_by_note;

    #[test]
    fn the_sized_by_note_names_the_app_and_its_device() {
        let note = |record: &str| sized_by_note(record.as_bytes(), Some(ClientId::new(3)));
        assert_eq!(
            note(r#"{"client":9,"client_name":"phux-rune/1.0","platform":"ios"}"#).as_deref(),
            Some("Sized by phux-rune's phone · Lock view size takes it back")
        );
        assert_eq!(
            note(r#"{"client":9,"client_name":null,"platform":"macos"}"#).as_deref(),
            Some("Sized by a Mac · Lock view size takes it back")
        );
        assert_eq!(
            note(r#"{"client":9}"#).as_deref(),
            Some("Sized by another client · Lock view size takes it back")
        );
        assert_eq!(
            note(r#"{"client":3,"platform":"ios"}"#),
            None,
            "this client"
        );
        assert_eq!(note("garbage"), None);
    }
}
