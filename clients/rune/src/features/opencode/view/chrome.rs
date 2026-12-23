//! Chrome helpers for OpenCode timeline panes: region cache stamps,
//! drag-drop hint, reconnecting dock placeholder, empty/looking states,
//! and the terminal fallback button.

use std::hash::{DefaultHasher, Hash, Hasher};

use phux_design::Tone;
use phux_protocol::ids::ResourceId;
use rune::{El, TextStyle, col, el, icon, row, text};
use session_view::TimelineHost as _;
use session_view::working::Waiting;

pub(super) use super::super::entry::pane_switch as open_terminal;
use super::super::live::{Seen, Stream};
use crate::desk::Desk;
use crate::ui::tokens::{Paint, Tokens};
use crate::ui::{Room, delay, empty_state, icons, pane_chip};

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
            session_view::timeline::projection_wanted_for(
                desk.transcript_source_id(),
                Some(native),
            ),
            session_view::style::narrow(),
            session_view::style::hover_none(),
            desk.composer_rim_card(),
        ),
    )
        .hash(&mut h);
    h.finish()
}

/// The tone a pane's connection status carries: a waiting request asks
/// for attention even while the stream is live, a stopped pane says why
/// it needs a hand, and live/connecting read as settled/working.
pub(super) const fn status_tone(seen: Seen<'_>, waiting: Option<Waiting>) -> Tone {
    if waiting.is_some() {
        return Tone::NeedsYou;
    }
    match seen {
        Seen::Open(Stream::Live) => Tone::Done,
        Seen::Open(Stream::Connecting | Stream::Down) | Seen::Looking => Tone::Working,
        Seen::Stopped(_) => Tone::NeedsYou,
    }
}

/// The words a waiting request adds to the pane's header, beside the
/// connection state.
pub(super) const fn waiting_note(waiting: Waiting) -> &'static str {
    match waiting {
        Waiting::Approval => "Permission required",
        Waiting::Answer => "Answer required",
    }
}

/// A small status indicator beside a pane's connection words.
pub(super) fn status_dot(tone: Tone, t: &Tokens) -> El {
    el().size(t.space.s2, t.space.s2)
        .radius(t.radius.full)
        .fill(t.status.tone(tone).ink)
        .shrink()
        .a11y_hidden()
}

/// Why a stopped pane isn't live, as a toned banner that reads as one
/// piece with the pane rather than another caption line.
pub(super) fn stopped_banner(words: &str, font: TextStyle, t: &Tokens) -> El {
    let tone = t.status.tone(Tone::NeedsYou);
    row()
        .role("status")
        .w_full()
        .items_center()
        .gap(t.space.s2)
        .px(t.space.s3)
        .py(t.space.s2)
        .radius(t.radius.md)
        .fill(tone.wash)
        .border(t.space.hairline, tone.edge)
        .child(
            icon(&icons::STATUS_NEEDS_YOU, t.icon.size.sm)
                .color(tone.ink)
                .a11y_hidden(),
        )
        .child(
            text(words.to_owned())
                .font(font)
                .color(t.roles.text.text.paint())
                .wrap()
                .grow(1.0)
                .min_w(0.0),
        )
}

/// Over the pane while files are dragged onto it: where they go.
pub(super) fn drop_hint(t: &Tokens) -> El {
    let ink = t.roles.text.text.paint();
    let content = row()
        .gap(t.space.s2)
        .items_center()
        .child(
            icon(&icons::PAPERCLIP, t.icon.size.md)
                .color(t.roles.accent.accent_text.paint())
                .a11y_hidden(),
        )
        .child(
            text("Drop to attach to the prompt")
                .font(t.ty.body)
                .color(ink),
        );
    col()
        .key("opencode-drop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(t.roles.layer.scrim.paint())
        .inert()
        .items_center()
        .justify_center()
        .child(pane_chip(
            content,
            Room::Roomy,
            Some(t.roles.border.focus.paint()),
            t,
        ))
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
            col()
                .w_full()
                .max_w(session_view::style::dock_w())
                .min_h(t.space.s16)
                .justify_center()
                .px(t.space.s3)
                .py(t.space.s2)
                .radius(t.radius.md)
                .fill(t.roles.layer.raised.paint())
                .border(t.space.hairline, t.roles.border.muted.paint())
                .child(
                    row()
                        .items_center()
                        .gap(t.space.s2)
                        .child(status_dot(Tone::Working, t))
                        .child(
                            text("Reconnecting to OpenCode…")
                                .role("status")
                                .font(t.ty.body)
                                .color(t.roles.text.dim.paint()),
                        ),
                ),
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
        .gap(t.space.s2)
        .pb(t.space.s6)
        .child(empty_state(
            Some(&icons::PROMPT),
            "OpenCode session",
            Some(words.to_owned()),
            &t.ty,
            t,
        ))
        .children(open_terminal(desk, id, t))
}
