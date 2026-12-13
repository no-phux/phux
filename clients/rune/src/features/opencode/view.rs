//! The window's side of the timeline: which panes draw one, following their
//! sessions each poll, and the pane itself: the timeline, and under it the
//! composer or a dock when the pane in front may write (`compose`).

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use opencode_kit::client::Incoming;
use phux_client_runtime::Client;
use phux_client_runtime::control::EndpointError;
use phux_config_core::labs::OPENCODE_TIMELINE;
use phux_protocol::agent_endpoint::{EndpointAnswer, EndpointRefusalCode, loopback_http};
use phux_protocol::ids::ResourceId;
use rune::{Cx, El, KeyEvent, Tx, Waker, col, el, row, text};
use rune_kit::ButtonVariant;
use session_view::TimelineHost;

use super::compose;
use super::live::{Seen, Stream, Target, credential};
use super::state::OpenCode;
use super::theme;
use super::why::Why;
use crate::desk::Desk;
use crate::ui::tokens::{Paint, Tokens};
use crate::ui::{Size, button, delay, empty_state};

mod phone;

/// OpenCode's id for the session the resource `id` is, when this window
/// draws it as a timeline: the lab is on and `id` is an OpenCode agent
/// session that names its native session.
pub(super) fn drawn<'a>(desk: &'a Desk, id: &ResourceId) -> Option<&'a str> {
    if !desk.labs.enabled(OPENCODE_TIMELINE) {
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

/// The timeline panes on screen and their OpenCode sessions, the
/// keyboard's first.
pub(super) fn on_screen(desk: &Desk) -> Vec<(ResourceId, String)> {
    let shown = desk.shown_resource();
    // A phone paints one resource. Its retained group is not asked for: only
    // the timeline on screen connects.
    let leaves = if desk.phone.is_some() {
        Vec::new()
    } else {
        desk.connection
            .layout
            .as_ref()
            .map_or_default(phux_client_core::layout::leaves)
    };
    let mut panes: Vec<(ResourceId, String)> = Vec::new();
    for id in shown.into_iter().chain(leaves.iter()) {
        let Some(native) = drawn(desk, id) else {
            continue;
        };
        if !panes.iter().any(|(seen, _)| seen == id) {
            panes.push((id.clone(), native.to_owned()));
        }
    }
    panes
}

/// The shortest wait the window is woken after for a retry, so a backoff
/// that is about due doesn't spin.
const LEAST_WAKE: Duration = Duration::from_millis(100);

/// Follow the sessions on screen and fold in what their servers sent:
/// ask the phux server where each one's OpenCode server is, connect to
/// the answers, and wake for the next retry. True when anything drawn may
/// have changed.
pub(crate) fn poll(desk: &mut Desk, clock: f64, tx: &mut Tx) -> bool {
    let mut changed = super::lifecycle::sync_source(desk);
    changed |= super::lifecycle::retire_undrawn(desk);
    if desk.connection_terminal() || desk.connection.client.is_none() {
        return changed;
    }
    // Never follow or query panes against a cached topology whose qualified
    // `view_server` disagrees with the runtime's newer `HELLO` server id.
    let live_server = desk.live_server_identity();
    if live_server.is_some() && live_server.as_deref() != desk.qualified_server_identity() {
        return changed;
    }
    let now = Instant::now();
    // A launch that has not listed its agent yet has no pane, so it must be
    // paced before the empty-panes return below, on the first launch too.
    changed |= super::launch::poll(desk, now, tx);
    let panes = on_screen(desk);
    let client = desk.connection.client.clone();
    let oc = &mut desk.features.opencode;
    changed |= oc.live.show(&panes, now);
    if panes.is_empty() && oc.active.is_none() && oc.sessions.is_empty() {
        return changed | oc.compose.recover_lost_receipts(&oc.live);
    }
    let active = panes.first().map(|(_, native)| native.clone());
    // The keyboard's pane, when it draws a timeline: the one that writes.
    let front = panes.first().map(|(id, _)| id.clone()).filter(|id| {
        desk.connection
            .shown
            .as_ref()
            .is_some_and(|s| &s.resource == id)
    });
    let oc = &mut desk.features.opencode;
    changed |= oc.active != active || oc.front != front;
    oc.active = active;
    oc.front = front;
    oc.clock = clock;
    oc.now_ms = wall_ms();
    // A fresh endpoint answer can replace a connection. Apply any write
    // receipts it has already supplied before dropping its inbox.
    changed |= drain(&mut desk.features.opencode, now);
    changed |= ask(desk, client.as_ref(), now);
    changed |= settle(desk, now);
    changed |= compose::sync(desk, tx);
    let oc = &mut desk.features.opencode;
    changed |= oc.compose.recover_lost_receipts(&oc.live);
    if let Some(wait) = oc.live.next(now) {
        tx.wake_after(wait.max(LEAST_WAKE));
    }
    changed | session_view::poll(desk, clock, tx)
}

fn drain(oc: &mut OpenCode, now: Instant) -> bool {
    let mut changed = false;
    for (heard, on, generation) in oc.live.drain(now) {
        changed |= fold(oc, heard, &on, generation);
    }
    changed
}

/// Send each ask that is due to the phux server; each answer comes back
/// on a worker and wakes the window. Nothing is sent to a server that
/// doesn't advertise the request or whose source is not qualified.
fn ask(desk: &mut Desk, client: Option<&Arc<Client>>, now: Instant) -> bool {
    if !desk.opencode_source_qualified() {
        return false;
    }
    let oc = &mut desk.features.opencode;
    let asks = oc.live.due(now);
    let changed = !asks.is_empty();
    for (id, number) in asks {
        let Some(client) = client else {
            oc.live.stop(&id, Why::NotConnected, now);
            continue;
        };
        let answer = oc.live.answerer(id.clone(), number);
        let call = client.with_control(|control| control.agent_session_endpoint(id.clone()));
        let call = match call {
            Ok(call) => call,
            Err(error) => {
                answer(Err(error));
                continue;
            }
        };
        let waker = oc.waker.clone();
        let asked = std::thread::Builder::new()
            .name("opencode-endpoint".to_owned())
            .spawn(move || {
                answer(pollster::block_on(call));
                if let Some(waker) = waker {
                    waker();
                }
            });
        if asked.is_err() {
            // No thread to wait on: ask again after the backoff.
            oc.live.stop(&id, Why::NotConnected, now);
        }
    }
    changed
}

/// Connect to each answer that came in, or stop its pane with why not.
/// True when one came in.
fn settle(desk: &mut Desk, now: Instant) -> bool {
    let answers = desk.features.opencode.live.answers();
    let heard = !answers.is_empty();
    for answer in answers {
        let target = target(desk, answer.result);
        let oc = &mut desk.features.opencode;
        match target {
            Ok(target) => {
                let waker = oc.waker.clone();
                oc.live.connect(&answer.id, target, waker.as_ref());
            }
            Err(why) => oc.live.stop(&answer.id, why, now),
        }
    }
    heard
}

/// Where this window reaches the endpoint in `result`: its loopback URL
/// when the server is this machine, else a forward of its port here.
fn target(desk: &mut Desk, result: Result<EndpointAnswer, EndpointError>) -> Result<Target, Why> {
    let endpoint = match result.map_err(|error| Why::from_error(&error))? {
        EndpointAnswer::Endpoint(endpoint) => endpoint,
        EndpointAnswer::Refused(refusal) => return Err(Why::Refused(refusal.code)),
    };
    // The server checked; a window that connects to it checks again.
    let Some((url, port)) = loopback_http(&endpoint.url).filter(|(_, p)| *p == endpoint.port)
    else {
        return Err(Why::Refused(EndpointRefusalCode::NotLoopback));
    };
    let secret = credential(endpoint.auth)?;
    let remote = desk.machines.current.is_some();
    let url = if remote {
        let here = desk.forward_loopback(port).map_err(Why::Forward)?;
        format!("http://{here}")
    } else {
        url
    };
    Ok(Target {
        url,
        secret,
        remote,
    })
}

fn fold(oc: &mut OpenCode, heard: Incoming, on: &HashSet<String>, generation: u64) -> bool {
    let sessions = &oc.sessions;
    let busy = |id: &str| sessions.get(id).is_some_and(|s| s.transcript.busy());
    let wrote = oc.compose.hear(&heard, generation, busy);
    wrote
        | match heard {
            Incoming::Messages { session, messages } => {
                oc.merge(session, messages);
                true
            }
            Incoming::Info(info) => {
                let renamed = oc.titles.get(&info.id) != Some(&info.title);
                oc.titles.insert(info.id, info.title);
                renamed
            }
            Incoming::Event { ty, data } => oc.apply(&ty, &data, on),
            Incoming::Opened
            | Incoming::Reconnected
            | Incoming::StreamDown(_)
            | Incoming::Unanswered(_)
            | Incoming::Failed(_) => true,
            _ => false,
        }
}

/// What the pane of `id` draws, when it draws a timeline: the transcript
/// once there is one, else what the connection is waiting on. A timeline
/// that stops being live keeps its transcript and says why above it.
pub(crate) fn pane(desk: &Desk, id: &ResourceId, t: &Tokens) -> Option<El> {
    let native = drawn(desk, id)?;
    let oc = &desk.features.opencode;
    let seen = oc.live.seen(id).unwrap_or(Seen::Looking);
    let held = oc.sessions.contains_key(native);
    Some(match seen {
        Seen::Open(_) => timeline(desk, id, native, seen, t),
        Seen::Looking | Seen::Stopped(_) if held => timeline(desk, id, native, seen, t),
        Seen::Looking => looking(desk, id, t),
        Seen::Stopped(why) => quiet(desk, id, &why.sentence(desk.machines.label()), t),
    })
}

/// The palette the timeline paints with: the window's tokens as the `phux`
/// theme, at the window's device scale.
fn palette(desk: &Desk, t: &Tokens) -> &'static session_view::palette::Pal {
    theme::apply(t, &desk.features.opencode.theme);
    session_view::scroller::set_device_scale(desk.scale.get());
    let phone = desk.phone.is_some();
    session_view::style::set_narrow(phone);
    session_view::style::set_pointer(phone, phone);
    session_view::palette::pal(t.dark())
}

/// The words over the timeline: its title, what it is, and the stream or
/// why it isn't live.
fn caption(desk: &Desk, native: &str, seen: Seen<'_>, writes: bool) -> String {
    let state = match seen {
        Seen::Open(Stream::Connecting) => Some("connecting".to_owned()),
        Seen::Open(Stream::Live) => Some("live".to_owned()),
        Seen::Open(Stream::Down) => Some("reconnecting".to_owned()),
        Seen::Looking => None,
        Seen::Stopped(why) => Some(why.sentence(desk.machines.label())),
    };
    // The window's title bar already names the resource; OpenCode's own
    // title, once fetched, is the one thing worth adding.
    let mut words = desk
        .session_title(native)
        .filter(|title| !title.trim().is_empty())
        .map_or_else(String::new, |title| format!("{title} · "));
    words.push_str(if writes {
        "OpenCode timeline"
    } else {
        "OpenCode timeline · read-only"
    });
    if let Some(state) = state {
        words.push_str(" · ");
        words.push_str(&state);
    }
    words
}

fn timeline(desk: &Desk, id: &ResourceId, native: &str, seen: Seen<'_>, t: &Tokens) -> El {
    let p = palette(desk, t);
    if desk.phone.is_some() {
        return phone::timeline(desk, id, native, seen, p, t);
    }
    let focused = id.clone();
    let writes = compose::writable(desk, id);
    let body = if writes {
        session_view::diagram::prepare(desk);
        session_view::timeline_area(desk, p, native, desk.transcript(native), Vec::new(), None)
    } else {
        session_view::read_only(desk, p, native, desk.transcript(native))
    };
    let dock = writes.then(|| write_dock(desk, id, p, t));
    let drop_hint = (writes && desk.features.opencode.compose.drop_over).then(|| drop_hint(t));
    let open = matches!(seen, Seen::Stopped(_))
        .then(|| open_terminal(desk, id, Size::SMALL, t))
        .flatten();
    let head = row()
        .w_full()
        .items_center()
        .gap(t.space.s2)
        .px(crate::ui::PAD)
        .pt(t.space.s2)
        .pb(t.space.s1)
        .child(
            text(caption(desk, native, seen, writes))
                .font(t.ty.caption)
                .color(t.roles.text.dim.paint())
                .wrap()
                .grow(1.0)
                .min_w(0.0),
        )
        .children(open);
    let pane = col()
        .key(format!("opencode-{id}"))
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .fill(t.roles.layer.ground.paint())
        .on_press(move |d: &mut Desk| d.focus_pane(&focused))
        .child(head)
        .child(el().w_full().grow(1.0).min_h(0.0).child(body))
        .children(dock)
        .children(drop_hint);
    if !writes {
        return pane;
    }
    // Files dropped anywhere on the pane join the prompt.
    pane.on_drop_files(|d: &mut Desk, paths, _| {
        d.features.opencode.compose.drop_over = false;
        compose::attach::paths(d, paths);
    })
    .on_drop_hover(|d: &mut Desk, over, _| d.features.opencode.compose.drop_over = over)
}

/// Over the pane while files are dragged onto it: where they go.
fn drop_hint(t: &Tokens) -> El {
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

/// What sits under the timeline of a pane that writes: phux's own question
/// while its ACP host waits on one for this session, else session-view's
/// composer, whose face turns into OpenCode's dock while a request waits.
fn write_dock(desk: &Desk, id: &ResourceId, p: &session_view::palette::Pal, t: &Tokens) -> El {
    // The Inbox, open over the pane, draws the same question's controls.
    let acp = (!desk.inbox.open)
        .then(|| compose::acp_panel(desk, id, t))
        .flatten();
    let Some(panel) = acp else {
        return session_view::composer::dock(desk, p);
    };
    col()
        .key("dock")
        .w_full()
        .items_center()
        .px(t.space.s3)
        .pb(t.space.s3)
        .child(
            col()
                .key("opencode-acp-question")
                .w_full()
                .max_w(session_view::style::dock_w())
                .gap(t.space.s2)
                .padding(t.space.s3)
                .radius(t.radius.md)
                .fill(t.roles.layer.raised.paint())
                .child(panel),
        )
}

/// Whether the OpenCode pane in front has the keyboard: its composer is
/// being typed in, or a dock stands in its place. Nothing it takes reaches
/// a terminal, and only commands that address no terminal run over it.
pub(crate) fn owns_keys(desk: &Desk) -> bool {
    use session_view::composer::ComposerHost as _;
    let Some(front) = desk.features.opencode.front.as_ref() else {
        return false;
    };
    compose::writable(desk, front)
        && (desk.composer_edit().focused
            || session_view::dock::shown(desk).is_some()
            || session_view::pickers::PickerHost::pickers(desk)
                .open()
                .is_some())
}

/// A key while the OpenCode pane in front has the keyboard
/// ([`owns_keys`]): its dock's, or nothing.
pub(crate) fn key(desk: &mut Desk, event: &KeyEvent, tx: &mut Tx) -> bool {
    owns_keys(desk) && compose::key(desk, event, tx)
}

/// The button that shows the session's terminal instead, when it has one.
fn open_terminal(desk: &Desk, id: &ResourceId, size: Size, t: &Tokens) -> Option<El> {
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
fn quiet(desk: &Desk, id: &ResourceId, words: &str, t: &Tokens) -> El {
    ground(id)
        .fill(t.roles.layer.ground.paint())
        .child(said(desk, id, words, t))
}

/// The pane before its server is found: the timeline's ground, and the
/// search said only once it takes long enough to notice. Most finds land
/// first, and the transcript then draws on the ground already there.
fn looking(desk: &Desk, id: &ResourceId, t: &Tokens) -> El {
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
    // The open picker, over the pane that writes.
    let writes = desk
        .features
        .opencode
        .front
        .as_ref()
        .is_some_and(|front| compose::writable(desk, front));
    if writes {
        for overlay in session_view::pickers::view::layer(desk, p) {
            crate::ui::kit_overlay(overlay);
        }
    }
}
