//! Switching sessions on the phone against a server that answers late:
//! the next session paged in by a swipe, a Sessions row tapped and the
//! switcher's Open, each answered 40 ms, 250 ms and two seconds later.
//! Only the home session streams at first, as a real attach leaves it:
//! the session switched to is asked for then (`ATTACH_RESOURCE`), its
//! first frame comes back after the delay, and a resize is answered with
//! a frame at the size asked, after the delay too.
//!
//! Besides the gate's rules, every frame must show something on the
//! stage: content, a page over it, or a cue that the next is coming.
//! A frame with none fails the cell, and so does one that, once the next
//! session is asked for and no page is up, still shows the old terminal
//! as what is there (not leaving).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use phux_client_runtime::control::{ControlOptions, ControlPlane, PredictionStyle};
use phux_client_runtime::{Client, Runtime};
use phux_protocol::caps::ServerCapabilities;
use phux_protocol::ids::{ResourceId, SessionId, WindowId};
use phux_protocol::wire::frame::{AttachTarget, Command, CommandResult, CommandValue, FrameKind};
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};
use phux_wire_fixtures::{HelloOk, attached, bootstrap_frames, decode_one};
use rune::Env;
use rune::TouchPhase::{Ended, Moved, Started};
use rune::motion_gate::{AllowRow, Job, Recording, Run};

use super::phone::PHONE;
use super::{Stage, cell, film, times};
use crate::desk::Desk;
use crate::test_support::live;

/// The sessions, one terminal each: the first streams from the start.
const SESSIONS: [&str; 3] = ["budget", "website", "mobile"];
/// The size every terminal has on the server before the phone asks.
const SERVER_SIZE: (u16, u16) = (120, 40);
/// Ink fainter than this reads as nothing on the stage.
const SEEN: f32 = 0.15;

pub(super) fn cells() -> Vec<(String, Job)> {
    vec![
        cell("phone/switch-canvas-next-40ms", || canvas_next(0.04)),
        cell("phone/switch-canvas-next-250ms", || canvas_next(0.25)),
        cell("phone/switch-canvas-next-2s", || canvas_next(2.0)),
        cell("phone/switch-sessions-row-40ms", || sessions_row(0.04)),
        cell("phone/switch-sessions-row-250ms", || sessions_row(0.25)),
        cell("phone/switch-sessions-row-2s", || sessions_row(2.0)),
        cell("phone/switch-switcher-open-40ms", || switcher_open(0.04)),
        cell("phone/switch-switcher-open-250ms", || switcher_open(0.25)),
        cell("phone/switch-switcher-open-2s", || switcher_open(2.0)),
    ]
}

pub(super) fn allow() -> Vec<AllowRow> {
    use super::phone::{DOCK, HOLDER};
    const ALL: &str = "phone/switch-";
    const ROW: &str = "phone/switch-sessions-row-";
    const SWITCHER: &str = "phone/switch-switcher-open-";
    vec![
        // What every phone page does on the way to the switch, as the
        // phone's own cells have it (`super::phone::allow`).
        AllowRow::new("fade-snap", "phone/phone-dock", ALL, DOCK).max(12),
        AllowRow::new("pop-in", "-modal", ALL, HOLDER).max(6),
        AllowRow::new(
            "jerk",
            "phone-switcher-layer-modal",
            SWITCHER,
            "the switcher Open closes starts its spring from rest, as a \
             system sheet does (`super::phone::allow`)",
        )
        .max(6),
        AllowRow::new(
            "jerk",
            "phone-page-",
            "phone/switch-canvas-next-",
            "the page let go hands its finger's speed on to its spring as \
             it goes on off the stage (`super::phone::allow`)",
        )
        .max(3),
        AllowRow::new(
            "ink-overlap",
            "",
            ROW,
            "Sessions comes up on frost over the terminal, which the gate reads \
             as ink under its list (`phone::FROST_INK`); it stays up over the \
             old terminal while the pick is on its way and leaves over the new",
        )
        .max(200),
        AllowRow::new(
            "",
            "phone-switcher-card",
            SWITCHER,
            "the switcher's own preview loading and paging, gated by its own \
             cells (`phone/switcher-*`): here it only leads to Open",
        )
        .max(12),
        AllowRow::new(
            "text-swap",
            "phone-switcher-open",
            SWITCHER,
            "the switcher's Open names the session paged to, as its own cells \
             have it",
        )
        .max(3),
    ]
}

fn canvas_next(delay: f64) -> Recording {
    let mut s = Switch::new(delay);
    let y = PHONE.1 * 0.5;
    s.stroke([320.0, y], [40.0, y + 6.0], 0.22);
    s.play(delay + 1.2);
    s.done()
}

fn sessions_row(delay: f64) -> Recording {
    let mut s = Switch::new(delay);
    s.tap("phone-back", 0.8);
    let row = crate::ui::element_keys::phone_pane(&ResourceId::local(2), false);
    s.tap(&row, delay + 1.2);
    s.done()
}

fn switcher_open(delay: f64) -> Recording {
    let mut s = Switch::new(delay);
    s.tap("phone-place", 0.8);
    s.tap("phone-switcher-next", 0.6);
    s.tap("phone-switcher-open", delay + 1.2);
    s.done()
}

thread_local! {
    /// This thread's cell's server, which the window's poll hears from.
    static SERVER: RefCell<Option<Server>> = const { RefCell::new(None) };
}

/// The fixture server: what it heard, answered `delay` seconds later.
struct Server {
    delay: f64,
    due: Vec<(f64, Vec<FrameKind>)>,
    sizes: HashMap<ResourceId, (u16, u16)>,
    streamed: HashSet<ResourceId>,
    ids: u64,
    /// What it was asked, and when: a terminal attached (`true`) or
    /// resized (`false`).
    asked: Vec<(f64, bool, ResourceId)>,
}

impl Server {
    /// Hear what `client` sent by `clock`, and deliver what is due.
    fn pump(&mut self, client: &Client, clock: f64) {
        let heard: Vec<FrameKind> = client
            .take_outbound()
            .iter()
            .map(|bytes| decode_one(bytes))
            .collect();
        let mut answer = Vec::new();
        for frame in heard {
            self.hear(frame, clock, &mut answer);
        }
        if !answer.is_empty() {
            self.due.push((clock + self.delay, answer));
        }
        let (ready, later) = std::mem::take(&mut self.due)
            .into_iter()
            .partition::<Vec<_>, _>(|(at, _)| *at <= clock + 1e-9);
        self.due = later;
        for frame in ready.into_iter().flat_map(|(_, frames)| frames) {
            client.feed(frame).expect("the server's frame");
        }
    }

    fn hear(&mut self, frame: FrameKind, clock: f64, answer: &mut Vec<FrameKind>) {
        match frame {
            FrameKind::Command {
                request_id,
                command: Command::AttachResource { terminal_id, .. },
            } => {
                answer.push(ok(request_id));
                self.asked.push((clock, true, terminal_id.clone()));
                self.streamed.insert(terminal_id.clone());
                answer.extend(self.frame_of(&terminal_id));
            }
            FrameKind::Command {
                request_id,
                command: Command::DetachResource { terminal_id, .. },
            } => {
                answer.push(ok(request_id));
                self.streamed.remove(&terminal_id);
            }
            FrameKind::Command {
                request_id,
                command: Command::GetScreen { terminal_id, .. },
            } => {
                let lines: Vec<String> = screen(&terminal_id, 12);
                let json = serde_json::json!({ "lines": lines }).to_string();
                answer.push(phux_wire_fixtures::command_value(
                    request_id,
                    CommandValue::Json(json),
                ));
            }
            FrameKind::ResizeTerminal {
                terminal_id,
                cols,
                rows,
                ..
            } => {
                self.asked.push((clock, false, terminal_id.clone()));
                let was = self.sizes.insert(terminal_id.clone(), (cols, rows));
                if was != Some((cols, rows)) && self.streamed.contains(&terminal_id) {
                    answer.extend(self.frame_of(&terminal_id));
                }
            }
            _ => {}
        }
    }

    /// `terminal`'s whole screen at its size, on a fresh stream.
    fn frame_of(&mut self, terminal: &ResourceId) -> [FrameKind; 3] {
        self.ids += 1;
        let (cols, rows) = self.sizes.get(terminal).copied().unwrap_or(SERVER_SIZE);
        let payload = screen(terminal, usize::from(rows)).join("\r\n");
        bootstrap_frames(terminal, [self.ids; 2], [cols, rows], payload.as_bytes())
    }
}

fn ok(request_id: u32) -> FrameKind {
    FrameKind::CommandResult {
        request_id,
        result: CommandResult::Ok,
    }
}

/// What `terminal` shows: its session's name down every row, so a frame
/// says whose screen it is.
fn screen(terminal: &ResourceId, rows: usize) -> Vec<String> {
    let n = terminal.local_id().unwrap_or(1) as usize;
    let session = SESSIONS.get(n - 1).copied().unwrap_or("budget");
    (0..rows)
        .map(|row| format!("{session} {row:02} ~/work/{session} $ make check"))
        .collect()
}

/// The window's poll, as the app runs it every frame, after the server's
/// news of this frame.
fn poll(desk: &mut Desk, clock: f64, tx: &mut rune::Tx) -> bool {
    if let Some(client) = desk.connection.client.clone() {
        SERVER.with(|server| {
            if let Some(server) = server.borrow_mut().as_mut() {
                server.pump(&client, clock);
            }
        });
    }
    desk.poll(clock, tx)
}

/// A client attached to `SESSIONS[0]`, the only session it streams.
fn home_only() -> (Arc<Client>, Vec<ResourceId>) {
    let client = Runtime::embedded(ControlOptions {
        attach: Some(AttachTarget::ByName(SESSIONS[0].into())),
        viewport: SERVER_SIZE,
        prediction_style: PredictionStyle::Plain,
        ..ControlOptions::default()
    });
    client.with_control(ControlPlane::connection_opened);
    let _ = client.take_outbound();
    client
        .feed(HelloOk::new(vec![1; 16], ServerCapabilities::new()).build())
        .expect("hello");
    let attach_id = client
        .take_outbound()
        .iter()
        .find_map(|bytes| match decode_one(bytes) {
            FrameKind::Attach { attach_id, .. } => Some(attach_id),
            _ => None,
        })
        .expect("an attach");
    let ids: Vec<_> = (1..=3).map(ResourceId::local).collect();
    let sessions =
        (1..=3u32).map(|n| SessionInfo::new(SessionId::new(n), SESSIONS[n as usize - 1]));
    let windows = (1..=3u32).map(|n| {
        WindowInfo::new(WindowId::new(n), SessionId::new(n), "shell")
            .with_active_resource(Some(ids[n as usize - 1].clone()))
    });
    let resources = (1..=3u32).map(|n| {
        let (cols, rows) = SERVER_SIZE;
        ResourceInfo::new(ids[n as usize - 1].clone(), WindowId::new(n), cols, rows)
            .with_session(Some(SessionId::new(n)))
    });
    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ids[0].clone())
        .with_sessions(sessions.collect())
        .with_windows(windows.collect())
        .with_resources(resources.collect());
    client
        .feed(attached(attach_id, snapshot, 1))
        .expect("attached");
    let (cols, rows) = SERVER_SIZE;
    let payload = screen(&ids[0], usize::from(rows)).join("\r\n");
    for frame in bootstrap_frames(&ids[0], [1, 1], [cols, rows], payload.as_bytes()) {
        client.feed(frame).expect("bootstrap");
    }
    client
        .feed(FrameKind::AttachReady { attach_id })
        .expect("attach ready");
    let _ = client.take_outbound();
    (Arc::new(client), ids)
}

/// A cell: the phone over [`home_only`], the server answering late.
struct Switch {
    s: Stage,
    blank: Vec<usize>,
    uncovered: Vec<usize>,
    /// Something stood in for the switch: the old terminal is not seen
    /// again as the next one arrives.
    stood_in: bool,
}

impl Switch {
    fn new(delay: f64) -> Self {
        let (client, ids) = home_only();
        let source = client
            .view_source(&ids[0], Some(&[1; 16]), 1)
            .expect("the home terminal's source");
        let view = client.create_view(&source).expect("a view");
        let mut desk = crate::test_support::window();
        desk.connection.client = Some(Arc::clone(&client));
        desk.connection.seed_view_sources(&[1; 16], &[source]);
        desk.connection.layout = Some(phux_client_core::layout::LayoutNode::Leaf(ids[0].clone()));
        desk.connection.shown = Some(crate::desk::Shown {
            resource: ids[0].clone(),
            view: Some(view),
        });
        desk.connection.status = client.status();
        desk.connection.topology = client.topology();
        desk.settings.motion = super::style();
        // At work, so Sessions lists it outside the folded Quiet band.
        let working = crate::test_support::server::agent(2, "claude", "working");
        desk.activities.apply(&working, &[]);
        let mut phone = crate::desk::phone::Phone::default();
        phone.keyboard = false;
        desk.phone = Some(phone);
        let streamed = HashSet::from([ids[0].clone()]);
        let sizes = ids.iter().map(|id| (id.clone(), SERVER_SIZE)).collect();
        SERVER.with(|server| {
            *server.borrow_mut() = Some(Server {
                delay,
                due: Vec::new(),
                sizes,
                streamed,
                ids: 10,
                asked: Vec::new(),
            });
        });
        let mut rt = live::live(desk, PHONE, Env::new(true, crate::test_support::SCALE));
        rt.poll = Some(poll);
        let mut run = Run::new(rt, super::HZ);
        // The phone fits the home terminal and the server answers: settled
        // before the first frame recorded.
        run.idle(1.5 + delay * 2.0);
        let film = film::Film::start(&mut run);
        let meter = film.is_none().then(|| times::Meter::start(&mut run));
        let mut s = Self {
            s: Stage { run, film, meter },
            blank: Vec::new(),
            uncovered: Vec::new(),
            stood_in: false,
        };
        s.step();
        s
    }

    /// One frame, checked for a stage with nothing on it.
    fn step(&mut self) {
        self.s.step();
        if blank_stage(&self.s.run.rt) {
            self.blank.push(self.s.run.rec.frames);
        }
        let rt = &self.s.run.rt;
        // In place, over the old terminal: a page paged away goes off the
        // stage on its own, still sliding as the next one lands.
        let old = rt.state.shown_resource() == Some(&ResourceId::local(1));
        let paging = (rt.state.phone.as_ref()).is_some_and(|p| p.swipe.leaving.is_some());
        self.stood_in |= rt.state.switch_covers() && !paging && old;
        let arrived = rt.state.shown_resource() == Some(&ResourceId::local(2));
        let resurfaced = self.stood_in && arrived && seen_on_stage(rt, old_text);
        if old_uncovered(rt) || resurfaced {
            self.uncovered.push(self.s.run.rec.frames);
        }
    }

    fn play(&mut self, secs: f64) {
        for _ in 0..crate::num::sat_usize((secs / self.s.run.dt).round()) {
            self.step();
        }
    }

    fn act(&mut self, what: &str, f: impl FnOnce(&mut rune::Runtime<Desk>)) {
        self.s.run.rec.input(what);
        f(&mut self.s.run.rt);
        self.step();
    }

    /// A finger taps `key`, held 50 ms, then `secs` play.
    fn tap(&mut self, key: &str, secs: f64) {
        let (x, y) = self
            .s
            .run
            .rt
            .find(key)
            .unwrap_or_else(|| panic!("no {key}"));
        self.act(&format!("tap {key}"), |rt| {
            let at = rt.clock;
            crate::mobile::touch(rt, 1, Started, x, y, at);
        });
        self.play(0.05);
        self.act(&format!("lift {key}"), |rt| {
            let at = rt.clock;
            crate::mobile::touch(rt, 1, Ended, x, y, at);
        });
        self.play(secs);
    }

    /// A thumb's eased drag from `from` to `to` over `travel` seconds.
    fn stroke(&mut self, from: [f32; 2], to: [f32; 2], travel: f64) {
        self.act("finger down", |rt| {
            let at = rt.clock;
            crate::mobile::touch(rt, 2, Started, from[0], from[1], at);
        });
        let n = crate::num::sat_u16((travel / self.s.run.dt).round().max(1.0));
        for k in 1..=n {
            let t = f32::from(k) / f32::from(n);
            let s = t * t * (3.0 - 2.0 * t);
            let (x, y) = (
                from[0] + (to[0] - from[0]) * s,
                from[1] + (to[1] - from[1]) * s,
            );
            self.act("finger moves", |rt| {
                let at = rt.clock;
                crate::mobile::touch(rt, 2, Moved, x, y, at);
            });
        }
        self.act("finger lifts", |rt| {
            let at = rt.clock;
            crate::mobile::touch(rt, 2, Ended, to[0], to[1], at);
        });
    }

    fn done(self) -> Recording {
        SERVER.with(|server| server.borrow_mut().take());
        let shown = self.s.run.rt.state.shown_resource().cloned();
        assert_eq!(
            shown,
            Some(ResourceId::local(2)),
            "the switch landed on the next session"
        );
        assert!(
            self.blank.is_empty(),
            "blank stage: frames {:?} show nothing on the stage",
            self.blank
        );
        assert!(
            self.uncovered.is_empty(),
            "old terminal: frames {:?} show it as what is there after the switch",
            self.uncovered
        );
        self.s.done()
    }
}

/// Whether the old terminal is on the stage as what is there, once the
/// next session is asked for: its text seen with no page over it (one
/// up or still leaving) and nothing standing in over it, while it is
/// still the terminal shown and not sliding or fading off.
fn old_uncovered(rt: &rune::Runtime<Desk>) -> bool {
    let d = &rt.state;
    let asked = d.selected_session_name().as_deref() == Some(SESSIONS[1]);
    let old = d.shown_resource() == Some(&ResourceId::local(1));
    let leaving = d.phone.as_ref().is_some_and(|p| p.swipe.leaving.is_some());
    if !asked || !old || leaving || d.phone_page().is_some() {
        return false;
    }
    let over = |e: &rune::ElementInfo| {
        e.key.as_deref().is_some_and(|k| {
            k.ends_with("-modal") || (k.starts_with("phone-switch-") && e.opacity >= 0.5)
        })
    };
    if seen_on_stage(rt, over) {
        return false;
    }
    seen_on_stage(rt, |e| !e.exiting && old_text(e))
}

/// Text of the old terminal's.
fn old_text(e: &rune::ElementInfo) -> bool {
    e.text
        .as_deref()
        .is_some_and(|t| t.contains("~/work/budget"))
}

/// Whether nothing is seen on the phone's stage: no ink at all inside
/// it, from the terminal, a page over it or a cue.
fn blank_stage(rt: &rune::Runtime<Desk>) -> bool {
    rt.presented("phone-spatial-stage").is_some()
        && !seen_on_stage(rt, |e| {
            e.text.as_deref().is_some_and(|t| !t.trim().is_empty())
        })
}

/// Whether an element that `is` holds for is seen inside the phone's
/// stage.
fn seen_on_stage(rt: &rune::Runtime<Desk>, is: impl Fn(&rune::ElementInfo) -> bool) -> bool {
    let Some((stage, _)) = rt.presented("phone-spatial-stage") else {
        return false;
    };
    let inside = |r: &[f32; 4]| {
        let x = r[0].max(stage[0]);
        let y = r[1].max(stage[1]);
        let right = (r[0] + r[2]).min(stage[0] + stage[2]);
        let bottom = (r[1] + r[3]).min(stage[1] + stage[3]);
        right - x > 1.0 && bottom - y > 1.0
    };
    rt.elements()
        .iter()
        .any(|e| is(e) && e.opacity >= SEEN && inside(&e.visible))
}

mod tests;
