//! Chrome helpers for OpenCode timeline panes: region cache stamps,
//! drag-drop hint, reconnecting dock placeholder, empty/looking states,
//! and the terminal fallback button.

use std::hash::{DefaultHasher, Hash, Hasher};

use phux_protocol::ids::ResourceId;
use rune::{El, col, el, row, text};
use rune_kit::ButtonVariant;
use session_view::TimelineHost as _;

use crate::desk::Desk;
use crate::ui::tokens::{Paint, Tokens};
use crate::ui::{Size, button, delay, empty_state};

/// Narrow region-cache stamp for `session-view`'s timeline body, strictly
/// excluding composer draft/hover/picker/slash-menu state so typing hits the
/// region cache without rebuilding the timeline.
pub(super) fn timeline_stamp(
    desk: &Desk,
    native: &str,
    writes: bool,
    p: &session_view::palette::Pal,
    t: &Tokens,
) -> u64 {
    let mut h = DefaultHasher::new();
    let oc = &desk.features.opencode;
    let waiting = match desk.session_waiting(native) {
        None => 0u8,
        Some(session_view::working::Waiting::Approval) => 1,
        Some(session_view::working::Waiting::Answer) => 2,
    };
    (
        (
            native,
            writes,
            t.version,
            (p.theme, p.generation, p.dark, p.forced, p.readable),
            desk.scale.get().to_bits(),
            desk.phone.is_some(),
            desk.transcript_source_id(),
            desk.transcript_version(native),
            desk.loading_error(native),
            desk.assistive(),
        ),
        (
            desk.reduced_motion(),
            desk.smooth_timeline(),
            desk.is_settled_software(),
            desk.is_session_stopped(native),
            waiting,
            oc.view_fx_rev,
            session_view::timeline::projection_wanted(),
            session_view::style::narrow(),
            session_view::style::hover_none(),
            desk.composer_rim_card(),
        ),
    )
        .hash(&mut h);
    h.finish()
}

/// Over the pane while files are dragged onto it: where they go.
pub(super) fn drop_hint(t: &Tokens) -> El {
    col()
        .key("opencode-drop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(t.roles.layer.scrim.paint())
        .inert()
        .items_center()
        .justify_center()
        .child(
            el().padding(t.space.s3)
                .radius(t.radius.md)
                .fill(t.roles.layer.overlay.paint())
                .border(t.space.hairline, t.roles.border.focus.paint())
                .child(
                    text("Drop to attach to the prompt")
                        .font(t.ty.body)
                        .color(t.roles.text.text.paint()),
                ),
        )
}

/// Inert, non-focusable dock placeholder shown while rechecking endpoint
/// authorization so the timeline geometry does not collapse and jump.
pub(super) fn reconnecting_dock(t: &Tokens) -> El {
    col()
        .key("opencode-reconnecting-dock")
        .w_full()
        .items_center()
        .px(t.space.s3)
        .pb(t.space.s3)
        .inert()
        .child(
            row()
                .w_full()
                .max_w(session_view::style::dock_w())
                .min_h(t.space.touch_min)
                .items_center()
                .px(t.space.s3)
                .radius(t.radius.md)
                .fill(t.roles.layer.raised.paint())
                .child(
                    text("Reconnecting to OpenCode…")
                        .role("status")
                        .font(t.ty.caption)
                        .color(t.roles.text.dim.paint()),
                ),
        )
}

/// The button that shows the session's terminal instead, when it has one.
pub(super) fn open_terminal(desk: &Desk, id: &ResourceId, size: Size, t: &Tokens) -> Option<El> {
    let terminal = desk
        .connection
        .topology
        .as_ref()
        .and_then(|topology| topology.agent_sessions.iter().find(|a| &a.id == id))
        .and_then(|agent| agent.parent.clone())?;
    let phone = desk.phone.is_some();
    let (label, variant) = if phone {
        ("Open terminal", ButtonVariant::Ghost)
    } else {
        ("Open its pane", ButtonVariant::Outline)
    };
    Some(
        button(
            "opencode-open-terminal",
            label,
            variant,
            size.touch(phone),
            t,
        )
        .on_press(move |d: &mut Desk| {
            let session = d.session_of_terminal(&terminal).unwrap_or_default();
            d.show(&terminal, &session);
        }),
    )
}

/// No transcript to draw: say what the connection waits on, and offer the
/// session's terminal.
pub(super) fn quiet(desk: &Desk, id: &ResourceId, words: &str, t: &Tokens) -> El {
    ground(id)
        .fill(t.roles.layer.ground.paint())
        .child(said(desk, id, words, t))
}

/// The pane before its server is found: the timeline's ground, and the
/// search said only once it takes long enough to notice. Most finds land
/// first, and the transcript then draws on the ground already there.
pub(super) fn looking(desk: &Desk, id: &ResourceId, t: &Tokens) -> El {
    let words = "Looking for this session's OpenCode server.";
    let said = said(desk, id, words, t).key(format!("opencode-{id}-looking"));
    ground(id)
        .fill(t.roles.layer.ground.paint())
        .child(delay::after(said, delay::LIST_AFTER, &desk.waits, t))
}

fn ground(id: &ResourceId) -> El {
    col()
        .key(format!("opencode-{id}"))
        .w_full()
        .h_full()
        .items_center()
        .justify_center()
}

fn said(desk: &Desk, id: &ResourceId, words: &str, t: &Tokens) -> El {
    col()
        .w_full()
        .items_center()
        .child(empty_state(
            None,
            "OpenCode session",
            Some(words.to_owned()),
            &t.ty,
            t,
        ))
        .children(open_terminal(desk, id, Size::LARGE, t))
}
