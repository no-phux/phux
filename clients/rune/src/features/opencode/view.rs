//! The window's side of the timeline: which panes draw one, following their
//! sessions each poll, and the pane itself: the timeline, and under it the
//! composer or a dock when the pane in front may write (`compose`).

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use phux_config_core::labs::OPENCODE_TIMELINE;
use phux_protocol::ids::ResourceId;
use rune::{Cx, El, KeyEvent, Tx, Waker, col, el, row, text};
use session_view::TimelineHost;
use session_view::working::Waiting;

use super::compose;
use super::live::{Seen, Stream};
use super::theme;
use super::why::Why;
use crate::desk::Desk;
use crate::ui::Rule;
use crate::ui::tokens::{Paint, Tokens};

mod chrome;
mod connect;
mod phone;

use chrome::{
    drop_hint, looking, open_terminal, quiet, reconnecting_dock, status_dot, status_tone,
    stopped_banner, timeline_stamp, waiting_note,
};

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

/// Snapshot reduced-motion and renderer tier from `cx` so `TimelineHost` reads
/// accurate values without threading `Cx` through `session-view`.
pub(crate) fn sync_view_env(desk: &Desk, reduced_motion: bool, cx: &Cx<Desk>) {
    let oc = &desk.features.opencode;
    oc.reduced_motion.set(reduced_motion);
    oc.render_tier.set(cx.render_tier());
}

/// Trim `session-view`'s thread-local timeline and tool caches while the window
/// rests, keeping the active session warm for 0 ms resume.
pub(crate) fn on_rest(desk: &Desk) -> bool {
    let active = desk.features.opencode.active.as_deref();
    let keep = active.map(|id| [id]);
    session_view::trim_caches_at_rest(keep.as_ref().map(|a| &a[..]), true);
    false
}

fn wall_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Only offscreen panes need a membership check (at most four warm panes).
/// A reused resource ID with another native session must lose its old lane.
pub(super) fn listed(
    topology: Option<&phux_client_runtime::control::Topology>,
) -> impl Fn(&ResourceId, &str) -> bool {
    move |id, native| {
        topology.is_none_or(|t| {
            t.agent_sessions
                .iter()
                .any(|a| &a.id == id && super::native_id(a) == Some(native))
        })
    }
}

/// The timeline panes on screen and their OpenCode sessions, the
/// keyboard's first.
pub(super) fn on_screen(desk: &Desk) -> Vec<(ResourceId, String)> {
    if !desk.labs.enabled(OPENCODE_TIMELINE)
        || desk
            .connection
            .topology
            .as_ref()
            .is_none_or(|t| t.agent_sessions.is_empty())
    {
        return Vec::new();
    }
    let shown = desk.shown_resource();
    // A phone paints one resource. Its retained group is not asked for: only
    // the timeline on screen connects.
    let leaves = if desk.phone.is_some() {
        Vec::new()
    } else {
        desk.connection
            .layout
            .as_ref()
            .map_or_default(phux_client_core::layout::LayoutNode::leaves)
    };
    let mut panes: Vec<(ResourceId, String)> = Vec::new();
    for id in shown.into_iter().chain(leaves) {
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

fn follow_pane(desk: &mut Desk, id: &ResourceId, native: &str) -> bool {
    let front = (desk.shown_resource() == Some(id)).then_some(id);
    let oc = &desk.features.opencode;
    if oc.front.as_ref() == front && oc.active.as_deref() == Some(native) {
        return false;
    }
    // The draft and model survive a switch. Menus belong to the old visit.
    compose::pick::close_stray(desk, false);
    let oc = &mut desk.features.opencode;
    oc.compose.slash = compose::slash::Slash::default();
    oc.front = front.cloned();
    if oc.active.as_deref() != Some(native) {
        oc.active = Some(native.to_owned());
        oc.view.ends.reopen(native);
    }
    true
}

fn recover_and_schedule(oc: &mut super::state::OpenCode, now: Instant, tx: &mut Tx) -> bool {
    let changed = oc.compose.recover_lost_receipts(&oc.live);
    if let Some(wait) = oc.live.next(now) {
        tx.wake_after(wait.max(LEAST_WAKE));
    }
    changed
}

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
    let attached = desk.connection.status == phux_client_runtime::control::Status::Attached;
    let recovered = attached && !desk.features.opencode.was_attached;
    desk.features.opencode.was_attached = attached;
    if recovered {
        changed |= desk.features.opencode.live.expedite_transport(now);
    }
    // A launch that has not listed its agent yet has no pane, so it must be
    // paced before the empty-panes return below, on the first launch too.
    changed |= super::launch::poll(desk, now, tx);
    changed |= super::auto::flip(desk);
    let panes = on_screen(desk);
    let client = desk.connection.client.clone();
    let oc = &mut desk.features.opencode;
    oc.clock = clock;
    oc.now_ms = wall_ms();
    let (shown_changed, receipts, retiring_sessions) =
        oc.live
            .show_with_topology(&panes, listed(desk.connection.topology.as_ref()), now);
    changed |= shown_changed;
    changed |= oc.fold_retiring_receipts(receipts);
    oc.mark_gapped(&retiring_sessions);
    let Some((id, native)) = panes.first() else {
        changed |= oc.active.take().is_some() | oc.front.take().is_some();
        oc.clear_media_fetcher();
        changed |= connect::drain(oc, now);
        changed |= recover_and_schedule(oc, now, tx);
        return changed | compose::pick::close_stray(desk, false);
    };
    changed |= follow_pane(desk, id, native);
    let oc = &mut desk.features.opencode;
    // A fresh endpoint answer can replace a connection. Apply any write
    // receipts it has already supplied before dropping its inbox.
    changed |= connect::drain(oc, now);
    changed |= oc.live.due_reads(now);
    changed |= connect::ask(desk, client.as_ref(), now);
    changed |= connect::settle(desk, now);
    sync_media_fetcher(&mut desk.features.opencode);
    changed |= compose::sync(desk, tx);
    land_scroll_return(desk, clock, tx);
    changed |= recover_and_schedule(&mut desk.features.opencode, now, tx);
    let view_changed = session_view::poll(desk, clock, tx);
    if view_changed {
        let oc = &mut desk.features.opencode;
        oc.view_fx_rev = oc.view_fx_rev.wrapping_add(1);
    }
    changed | view_changed
}

fn land_scroll_return(desk: &mut Desk, clock: f64, tx: &mut Tx) {
    let Some(native) = desk.features.opencode.active.clone() else {
        return;
    };
    let Some(row) = desk
        .features
        .opencode
        .view
        .ends
        .due_row(&native)
        .map(str::to_owned)
    else {
        return;
    };
    let found = desk
        .transcript(&native)
        .is_some_and(|transcript| session_view::timeline::has_row(desk, transcript, &row));
    if found {
        desk.features.opencode.view.ends.land(&native, tx);
    } else if desk.features.opencode.view.ends.wait(&native, clock) {
        tx.wake_after(Duration::from_millis(250));
    }
}

fn sync_media_fetcher(oc: &mut super::state::OpenCode) {
    let Some(front) = oc.front.as_ref() else {
        oc.clear_media_fetcher();
        return;
    };
    let Some(generation) = oc.live.media_conn_generation(front) else {
        oc.clear_media_fetcher();
        return;
    };
    if oc.media_conn_gen == Some(generation) {
        return;
    }
    let Some((generation, fetch)) = oc.live.media_fetcher(front) else {
        oc.clear_media_fetcher();
        return;
    };
    oc.view.media.set_fetch(fetch);
    oc.media_conn_gen = Some(generation);
}

/// What the pane of `id` draws, when it draws a timeline: the transcript
/// once there is one, else what the connection is waiting on. A timeline
/// that stops being live keeps its transcript and says why above it.
pub(crate) fn pane(desk: &Desk, id: &ResourceId, t: &Tokens) -> Option<El> {
    let native = drawn(desk, id)?;
    let oc = &desk.features.opencode;
    let seen = oc.live.seen(id).unwrap_or(Seen::Looking);
    let held = oc.sessions.contains_key(native) && oc.live.may_show_cached(id, native);
    Some(match seen {
        Seen::Open(_) => timeline(desk, id, native, seen, t),
        Seen::Stopped(why @ (Why::Denied | Why::Satellite(_))) => {
            quiet(desk, id, &why.sentence(desk.machines.label()), t)
        }
        Seen::Looking | Seen::Stopped(_) if held => timeline(desk, id, native, seen, t),
        Seen::Looking => looking(desk, id, t),
        Seen::Stopped(why) => quiet(desk, id, &why.sentence(desk.machines.label()), t),
    })
}

/// The palette the timeline paints with: the window's tokens as the `phux`
/// theme, at the window's device scale.
fn palette(desk: &Desk, t: &Tokens) -> Arc<session_view::palette::Pal> {
    theme::apply(t, &desk.features.opencode.theme);
    session_view::scroller::set_device_scale(desk.scale.get());
    let phone = desk.phone.is_some();
    session_view::style::set_narrow(phone);
    session_view::style::set_pointer(phone, phone);
    session_view::palette::pal(t.dark())
}

/// Looking reaches a timeline only when there is history to reconnect.
/// A stopped stream has a full explanation instead of a second status.
const fn connection(seen: Seen<'_>, writes: bool) -> &'static str {
    match (seen, writes) {
        (Seen::Looking | Seen::Open(Stream::Down), false) => "Reconnecting… · read-only",
        (Seen::Looking | Seen::Open(Stream::Down), true) => "Reconnecting…",
        (Seen::Open(Stream::Connecting), false) => "Connecting… · read-only",
        (Seen::Open(Stream::Connecting), true) => "Connecting…",
        (Seen::Open(Stream::Live), false) => "Live · read-only",
        (Seen::Open(Stream::Live), true) => "Live",
        (Seen::Stopped(_), _) => "Read-only",
    }
}

/// Only the transcript is cached. Both shells measure their own header
/// above the scroll viewport, including wrapped connection states.
fn transcript_area(
    desk: &Desk,
    native: &str,
    writes: bool,
    p: &session_view::palette::Pal,
    t: &Tokens,
) -> El {
    let stamp = timeline_stamp(desk, native, writes, p, t);
    let body = rune::region_with(format!("opencode-body-{native}"), stamp, || {
        session_view::diagram::prepare(desk);
        session_view::timeline_area(desk, p, native, desk.transcript(native), Vec::new(), None)
    });
    el().w_full().grow(1.0).min_h(0.0).child(body)
}

fn timeline_dock(
    desk: &Desk,
    id: &ResourceId,
    writes: bool,
    t: &Tokens,
    composer: impl FnOnce() -> Option<El>,
) -> Option<El> {
    if writes {
        return composer();
    }
    (desk.shown_resource() == Some(id) && desk.features.opencode.live.rechecking(id))
        .then(|| reconnecting_dock(t))
}

fn timeline(desk: &Desk, id: &ResourceId, native: &str, seen: Seen<'_>, t: &Tokens) -> El {
    let p = palette(desk, t);
    let writes = compose::writable(desk, id);
    let body = transcript_area(desk, native, writes, &p, t);
    if desk.phone.is_some() {
        return phone::timeline(desk, id, seen, writes, body, &p, t);
    }
    let dock = timeline_dock(desk, id, writes, t, || Some(write_dock(desk, id, &p, t)));
    let focused = id.clone();
    let drop_hint = (writes && desk.features.opencode.compose.drop_over).then(|| drop_hint(t));
    let pane = col()
        .key(format!("opencode-{id}"))
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .fill(t.roles.layer.ground.paint())
        .cursor(rune::Cursor::Default)
        .on_press(move |d: &mut Desk| d.focus_pane(&focused))
        .child(header(
            desk,
            id,
            seen,
            desk.session_waiting(native),
            connection(seen, writes),
            t,
        ))
        .child(body)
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

fn header(
    desk: &Desk,
    id: &ResourceId,
    seen: Seen<'_>,
    waiting: Option<Waiting>,
    status: &str,
    t: &Tokens,
) -> El {
    let mut caption = String::new();
    if !super::entry::pane_header(desk)
        && !super::entry::in_title_bar(desk, id)
        && let Some(row) = desk.addressable_of(id)
    {
        caption.push_str(&row.label);
        caption.push_str(" · ");
    }
    caption.push_str("OpenCode · ");
    caption.push_str(status);
    if let Some(waiting) = waiting {
        caption.push_str(" · ");
        caption.push_str(waiting_note(waiting));
    }
    let line = row()
        .w_full()
        .items_center()
        .gap(t.space.s2)
        .px(crate::ui::PAD)
        .pt(t.space.s2)
        .pb(t.space.s1)
        .child(status_dot(status_tone(seen, waiting), t))
        .child(
            text(caption)
                .font(t.ty.caption)
                .color(t.roles.text.dim.paint())
                .wrap()
                .grow(1.0)
                .min_w(0.0),
        )
        .children(open_terminal(desk, id, t));
    let header = col().w_full().child(line);
    let header = match seen {
        Seen::Stopped(why) => header.child(col().w_full().px(crate::ui::PAD).pb(t.space.s2).child(
            stopped_banner(&why.sentence(desk.machines.label()), t.ty.caption, t),
        )),
        _ => header,
    };
    header.child(Rule::Muted.inset(crate::ui::PAD, t))
}

/// Phone headers and narrow splits keep each choice visible, even without hover.
pub(super) fn compact_choices(desk: &Desk, p: &session_view::palette::Pal, height: f32) -> El {
    use opencode_kit::model::{capitalize, effort_label, is_default_effort};
    use opencode_pickers::{Kind, PickerHost as _, view};
    use phux_design::tokens::SPACE;

    let selected = desk.selection();
    let choice = |kind, name: &str, label: &str| {
        view::trigger(desk, p, kind, label, p.muted, false)
            .label(format!("{name}: {label}"))
            .px(SPACE.s1)
            .center()
            .min_w(SPACE.touch_min)
            .h(height)
            .shrink()
    };
    let model = desk.pickers().model_name(&selected.model);
    let model = if model.is_empty() { "Model" } else { &model };
    row()
        .grow(1.0)
        .min_w(0.0)
        .items_center()
        .children(
            desk.picker_show_agent()
                .then(|| choice(Kind::Agent, "Agent", &capitalize(&selected.agent))),
        )
        .child(choice(Kind::Model, "Model", model).grow(1.0))
        .children(desk.has_effort().then(|| {
            let effort = &selected.model.variant;
            let label = if is_default_effort(effort) {
                "Default".to_owned()
            } else {
                effort_label(effort)
            };
            choice(Kind::Effort, "Effort", &label)
        }))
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
            crate::ui::card(crate::ui::CardSize::Compact, t)
                .key("opencode-acp-question")
                .w_full()
                .max_w(session_view::style::dock_w())
                .gap(t.space.s2)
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
            || compose::slash::is_open(desk)
            || session_view::dock::shown(desk).is_some()
            || opencode_pickers::PickerHost::pickers(desk).open().is_some())
}

/// A key while the OpenCode pane in front has the keyboard
/// ([`owns_keys`]): its dock's, or nothing.
pub(crate) fn key(desk: &mut Desk, event: &KeyEvent, tx: &mut Tx) -> bool {
    owns_keys(desk) && compose::key(desk, event, tx)
}

/// The timeline's image viewer, diagram lightbox and code dialog, above
/// the window, while a pane draws a timeline.
pub(crate) fn overlays(desk: &Desk, t: &Tokens, cx: &mut Cx<Desk>) {
    if desk.features.opencode.active.is_none() {
        return;
    }
    let p = palette(desk, t);
    let p = &*p;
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
        for overlay in compose::slash::layer(desk, p, cx) {
            crate::ui::kit_overlay(overlay);
        }
        if desk.phone.is_none() {
            for overlay in opencode_pickers::view::layer(desk, p) {
                crate::ui::kit_overlay(overlay);
            }
        }
    }
}
