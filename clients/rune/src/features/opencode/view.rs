//! The window's side of the timeline: which panes draw one, following their
//! sessions each poll, and the pane itself.

use std::time::{SystemTime, UNIX_EPOCH};

use opencode_kit::client::Incoming;
use phux_config_core::labs::OPENCODE_TIMELINE;
use phux_protocol::ids::ResourceId;
use rune::{Cx, El, Tx, Waker, col, el, text};
use rune_kit::ButtonVariant;
use session_view::TimelineHost;

use super::live::Stream;
use super::state::OpenCode;
use super::theme;
use crate::desk::Desk;
use crate::ui::tokens::{Paint, Tokens};
use crate::ui::{Size, button, empty_state};

/// OpenCode's id for the session the resource `id` is, when this window
/// draws it as a timeline: the lab is on, the window is not a phone, and
/// `id` is an OpenCode agent session that names its native session.
fn drawn<'a>(desk: &'a Desk, id: &ResourceId) -> Option<&'a str> {
    if desk.phone.is_some() || !desk.labs.enabled(OPENCODE_TIMELINE) {
        return None;
    }
    let topology = desk.connection.topology.as_ref()?;
    let agent = topology.agent_sessions.iter().find(|a| &a.id == id)?;
    super::native_id(agent)
}

/// Whether the resource `id` is drawn as a timeline rather than a terminal
/// or a document.
pub(crate) fn shows(desk: &Desk, id: &ResourceId) -> bool {
    drawn(desk, id).is_some()
}

/// Wakes for decoded media, display math and the live connection.
pub(crate) fn listen(desk: &mut Desk, waker: &Waker) {
    let oc = &mut desk.features.opencode;
    oc.view.setup(waker.clone(), false);
    oc.waker = Some(waker.clone());
}

fn wall_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// The OpenCode sessions on screen, the keyboard's first.
fn on_screen(desk: &Desk) -> Vec<String> {
    let shown = desk.shown_resource();
    let leaves = desk
        .connection
        .layout
        .as_ref()
        .map(phux_client_core::layout::leaves)
        .unwrap_or_default();
    let mut ids: Vec<String> = Vec::new();
    for native in shown
        .into_iter()
        .chain(leaves.iter())
        .filter_map(|id| drawn(desk, id))
    {
        if !ids.iter().any(|seen| seen == native) {
            ids.push(native.to_owned());
        }
    }
    ids
}

/// Follow the sessions on screen and fold in what the server sent. True
/// when anything drawn may have changed.
pub(crate) fn poll(desk: &mut Desk, clock: f64, tx: &mut Tx) -> bool {
    let ids = on_screen(desk);
    let oc = &mut desk.features.opencode;
    if ids.is_empty() && oc.active.is_none() && oc.sessions.is_empty() {
        return false;
    }
    let active = ids.first().cloned();
    let mut changed = oc.active != active;
    oc.active = active;
    oc.clock = clock;
    oc.now_ms = wall_ms();
    for id in &ids {
        let waker = oc.waker.clone();
        oc.live.follow(id, waker.as_ref());
    }
    for heard in oc.live.drain() {
        changed |= fold(oc, heard);
    }
    changed | session_view::poll(desk, clock, tx)
}

fn fold(oc: &mut OpenCode, heard: Incoming) -> bool {
    match heard {
        Incoming::Messages { session, messages } => {
            oc.merge(session, messages);
            true
        }
        Incoming::Info(info) => {
            let renamed = oc.titles.get(&info.id) != Some(&info.title);
            oc.titles.insert(info.id, info.title);
            renamed
        }
        Incoming::Event { ty, data } => oc.apply(&ty, &data),
        Incoming::Opened
        | Incoming::Reconnected
        | Incoming::StreamDown(_)
        | Incoming::Unanswered(_) => true,
        _ => false,
    }
}

/// What the pane of `id` draws, when it draws a timeline.
pub(crate) fn pane(desk: &Desk, id: &ResourceId, t: &Tokens) -> Option<El> {
    let native = drawn(desk, id)?;
    let oc = &desk.features.opencode;
    if !oc.sessions.contains_key(native) && !oc.live.connected() {
        return Some(quiet(desk, id, t));
    }
    Some(timeline(desk, id, native, t))
}

/// The palette the timeline paints with: the window's tokens as the `phux`
/// theme, at the window's device scale.
fn palette(desk: &Desk, t: &Tokens) -> &'static session_view::palette::Pal {
    theme::apply(t, &desk.features.opencode.theme);
    session_view::scroller::set_device_scale(desk.scale.get());
    session_view::palette::pal(t.dark())
}

/// The words over the timeline: its title, what it is, and the stream.
fn caption(desk: &Desk, native: &str) -> String {
    let oc = &desk.features.opencode;
    let stream = oc.live.connected().then_some(match oc.live.stream {
        Stream::Connecting => "connecting",
        Stream::Live => "live",
        Stream::Down => "reconnecting",
    });
    // The window's title bar already names the resource; OpenCode's own
    // title, once fetched, is the one thing worth adding.
    let mut words = desk
        .session_title(native)
        .map_or_else(String::new, |title| format!("{title} · "));
    words.push_str("OpenCode timeline · read-only");
    if let Some(stream) = stream {
        words.push_str(" · ");
        words.push_str(stream);
    }
    words
}

fn timeline(desk: &Desk, id: &ResourceId, native: &str, t: &Tokens) -> El {
    let p = palette(desk, t);
    let focused = id.clone();
    let body = session_view::read_only(desk, p, native, desk.transcript(native));
    col()
        .key(format!("opencode-{id}"))
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .fill(t.roles.layer.ground.paint())
        .on_press(move |d: &mut Desk| d.focus_pane(&focused))
        .child(
            text(caption(desk, native))
                .font(t.ty.caption)
                .color(t.roles.text.dim.paint())
                .px(crate::ui::PAD)
                .pt(t.space.s2)
                .pb(t.space.s1),
        )
        .child(el().w_full().grow(1.0).min_h(0.0).child(body))
}

/// No way to reach OpenCode yet: say so, and offer the session's terminal.
fn quiet(desk: &Desk, id: &ResourceId, t: &Tokens) -> El {
    let parent = desk
        .connection
        .topology
        .as_ref()
        .and_then(|topology| topology.agent_sessions.iter().find(|a| &a.id == id))
        .and_then(|agent| agent.parent.clone());
    let open = parent.map(|terminal| {
        button(
            "opencode-open-terminal",
            "Open the terminal",
            ButtonVariant::Outline,
            Size::LARGE,
            t,
        )
        .on_press(move |d: &mut Desk| d.show(&terminal, ""))
    });
    col()
        .key(format!("opencode-{id}"))
        .w_full()
        .h_full()
        .items_center()
        .justify_center()
        .fill(t.roles.layer.ground.paint())
        .child(empty_state(
            None,
            "OpenCode session",
            Some(
                "This window can't reach its OpenCode server yet. The session's terminal \
                 shows the same conversation."
                    .to_owned(),
            ),
            &t.ty,
            t,
        ))
        .children(open)
}

/// The timeline's image viewer, diagram lightbox and code dialog, above
/// the window, while a pane draws a timeline.
pub(crate) fn overlays(desk: &Desk, t: &Tokens, cx: &mut Cx<Desk>) {
    if desk.features.opencode.active.is_none() {
        return;
    }
    let p = palette(desk, t);
    for overlay in session_view::overlays(desk, p, cx) {
        crate::ui::kit_overlay(overlay);
    }
}
