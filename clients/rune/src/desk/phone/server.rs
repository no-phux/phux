//! A computer over protocol 2 on the phone: what typing, a finger and the
//! clock do to it. What it is, is in [`crate::server`].
//!
//! The view of 1.x has the same gestures with its own terminals under them
//! (`touch.rs`, `coast.rs`). Here they move one picture ([`Pane::scroll`]),
//! which may also be larger than the phone.
//!
//! [`Pane::scroll`]: crate::server::pane::Pane::scroll

use std::time::Duration;

use phux_client::blocks::forward::Ports;
use phux_client_core::keys::key_events_for_text;
use phux_client_core::shown::Letter;
use phux_client_runtime::Target;
use phux_client_runtime::control::Status;
use phux_protocol::input::InputEvent;
use phux_protocol::input::mouse::{MouseAction, MouseButton, MouseEvent};
use phux_protocol::v2 as wire;
use rune::{Drag, Mods, Phase, Tx};

use super::super::{Desk, NoticeKind};
use super::swipe::Across;
use super::touch::{HOLD, SLOP};
use crate::keys::{self, Typed};
use crate::server::given::{Place, What};
use crate::server::{Server, Turn};

mod approvals;
mod beside;
mod changes;
mod choosing;
mod commands;
mod composer;
mod files;
mod find;
mod linked;
mod links;
mod paper;
mod paste;
mod scroll;
mod slot;
mod swipe;
mod switcher;
mod talk;
mod version;

pub(crate) use beside::blocks_here;
pub(crate) use slot::Slot;

/// How long the room must keep its size before the server hears of it, in
/// seconds: a keyboard on its way up is one change, not twenty.
const RESTS: f64 = 0.12;

/// A computer over protocol 2, and the finger on it.
#[derive(Debug)]
pub(crate) struct OnPhone {
    pub(crate) server: Server,
    /// Where it is looked for. A test has none.
    pub(crate) target: Option<Target>,
    /// The ports of it that are had here, from the first page on.
    pub(crate) ports: Option<Ports>,
    /// Set while the view of 1.x is on the screen.
    pub(crate) aside: Option<Aside>,
    /// How the connection of that view was at the last turn.
    pub(crate) old: Status,
    /// The room its picture is drawn in, in points.
    pub(crate) room: [f32; 2],
    /// The size the server was told, and one it is not told yet, with when
    /// the room got it.
    size: Option<wire::Size>,
    next: Option<(wire::Size, f64)>,
    touch: Option<Touch>,
    coast: Option<Coast>,
    theme: Option<phux_client_runtime::engine::TerminalTheme>,
}

/// Why the view of 1.x is on the screen instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Aside {
    /// Only a 1.x server is there.
    OnlyOld,
    /// The person looks at the older one of two.
    Chosen,
}

/// What a finger does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// It is a tap if it lifts here.
    Pending,
    Scroll,
    /// It chooses words from this letter on.
    Choose(Letter),
    /// It moves a picture that is wider than the phone.
    Slide,
    /// It carries the page to the tab beside.
    Page,
    /// It pulls the list of sessions in.
    Pull,
    /// Nothing more.
    Nothing,
}

#[derive(Debug)]
struct Touch {
    mode: Mode,
    /// When it landed, and where it is, in the room.
    since: f64,
    at: [f32; 2],
    /// How much of its way was used.
    used: [f32; 2],
    /// What is left of a line that is a key or a wheel's step to a program.
    rest: f32,
    /// How far it went past the oldest line.
    past: f32,
    across: Across,
    down: Across,
}

/// What a finger left behind.
#[derive(Debug, Clone, Copy)]
struct Coast {
    at: [f32; 2],
    speed: f32,
    since: f64,
    rest: f32,
}

impl OnPhone {
    pub(crate) const fn new(server: Server) -> Self {
        Self {
            server,
            target: None,
            ports: None,
            aside: None,
            old: Status::Idle,
            room: [0.0; 2],
            size: None,
            next: None,
            touch: None,
            coast: None,
            theme: None,
        }
    }

    /// See that the next turn comes for what goes by the clock.
    fn wakes(&mut self, tx: &mut Tx) {
        if let Some(left) = self.server.listen_again() {
            tx.wake_after(left);
        }
        if self.server.sends_files() {
            // They end by it when the computer stays away.
            tx.wake_after(Duration::from_secs(1));
        }
    }

    /// The size to tell the server, once the room keeps it. How long until
    /// then, else.
    fn settle_size(&mut self, now: wire::Size, clock: f64) -> Option<f64> {
        if self.size.is_none() || self.size.as_ref() == Some(&now) {
            self.size = Some(now);
            self.next = None;
            return None;
        }
        match &self.next {
            Some((next, since)) if *next == now => {
                let left = RESTS - (clock - since);
                if left > 0.0 {
                    return Some(left);
                }
                self.size = Some(now);
                self.next = None;
                None
            }
            _ => {
                self.next = Some((now, clock));
                Some(RESTS)
            }
        }
    }
}

impl Desk {
    /// Show this computer over protocol 2.
    #[cfg(test)]
    pub(crate) fn show_server(&mut self, server: Server) {
        self.put_server(Box::new(OnPhone::new(server)));
    }

    /// The computer over protocol 2 while that is on the screen.
    pub(crate) fn on_server(&self) -> Option<&OnPhone> {
        self.phone.server().filter(|on| on.aside.is_none())
    }

    /// The computer on screen, if it speaks protocol 2.
    pub(crate) fn server(&self) -> Option<&Server> {
        Some(&self.on_server()?.server)
    }

    /// What there is new from it. True when the screen is another.
    pub(in crate::desk) fn poll_server(&mut self, tx: &mut Tx) -> bool {
        let left = self.poll_left(tx)
            | self.poll_behind(tx)
            | self.tick_held(tx)
            | self.tick_inbox(tx)
            | self.poll_ports_of_server();
        self.choose_version();
        let Some(mut on) = self.take_server() else {
            return left;
        };
        self.dress_server(&mut on);
        let shows = on.aside.is_none();
        if shows
            && on.room[1] > 1.0
            && let Some(left) = on.settle_size(self.server_size(on.room), self.clock)
        {
            tx.wake_after(Duration::from_secs_f64(left));
        }
        on.server.set_seen(self.focused && shows);
        let turn = on.server.poll(on.size.as_ref().filter(|_| shows));
        on.wakes(tx);
        self.put_server(on);
        self.keep_find_on_server(tx);
        self.stand_line();
        let coasted = self.coast_server(tx) | self.hold_server(tx) | self.land_swipe(tx);
        self.took_turn(turn) | self.poll_switcher_of_server() | coasted | left
    }

    /// Give the picture the colors of the theme that is chosen.
    fn dress_server(&self, on: &mut OnPhone) {
        let theme = Some(self.terminal_theme());
        let Some(pane) = &mut on.server.pane else {
            on.theme = None;
            return;
        };
        if on.theme != theme && pane.dress(theme.as_ref()) {
            on.theme = theme;
        }
    }

    /// The system turned dark or light, which brings no turn of its own.
    pub(crate) fn dress_server_now(&mut self) {
        let Some(mut on) = self.take_server() else {
            return;
        };
        self.dress_server(&mut on);
        if let Some(pane) = &mut on.server.pane {
            pane.draw();
        }
        self.put_server(on);
    }

    /// Say what a turn brought, and have its picture ready to paint.
    pub(crate) fn took_turn(&mut self, mut turn: Turn) -> bool {
        self.took_changes(&mut turn);
        self.settle_drafts(std::mem::take(&mut turn.drafts));
        for refused in turn.refused {
            self.input_refusals += 1;
            self.say(NoticeKind::Error, refused);
        }
        for (why, said) in turn.unheard {
            self.keep_words(&format!("{why}. It was for: {said}"), said);
        }
        if let Some(there) = turn.beyond {
            self.open_linked_block(there);
        }
        if let Some(on) = self.phone.server_mut() {
            if turn.moved {
                on.touch = None;
                on.coast = None;
                on.theme = None;
            }
            if let Some(pane) = &mut on.server.pane {
                pane.draw();
            }
        }
        turn.changed
    }

    fn server_size(&self, room: [f32; 2]) -> wire::Size {
        let metrics = self.metrics();
        let (width, height) = metrics.fit(room);
        wire::Size {
            width: width.into(),
            height: height.into(),
            unit: wire::Open::Known(wire::SizeUnit::Cells),
            cell: Some(metrics.cell_px()),
        }
    }

    fn server_cell(&self) -> [f32; 2] {
        let metrics = self.metrics();
        [metrics.cell_w, metrics.cell_h]
    }

    /// Typing goes to the computer over protocol 2 while that is on screen.
    /// False when it is not.
    pub(in crate::desk) fn type_into_server(&mut self, typed: &Typed) -> bool {
        if self.reads_paper() {
            return true;
        }
        let events: Vec<_> = match typed {
            Typed::Text(text) => key_events_for_text(text),
            Typed::Key(event) => vec![event.clone()],
        };
        let events: Vec<_> = events.into_iter().map(InputEvent::Key).collect();
        self.give(What::Typing, self.place_of_server(), &events)
    }

    /// The program over protocol 2 on the screen.
    pub(crate) fn place_of_server(&self) -> Option<Place> {
        self.server()?.place()
    }

    /// The person put something in: they look at where it goes from now on.
    /// False when no computer over protocol 2 is on the screen.
    fn give(&mut self, what: What, to: Option<Place>, events: &[InputEvent]) -> bool {
        let on = self.phone.server_mut().filter(|on| on.aside.is_none());
        let Some(on) = on else {
            return false;
        };
        on.coast = None;
        if let Some(pane) = &mut on.server.pane
            && pane.come_back()
        {
            pane.draw();
        }
        if let Some(why) = on.server.put(what, to, events) {
            self.input_refusals += 1;
            self.say(NoticeKind::Error, why);
        }
        true
    }

    /// One step of the finger on the picture, `at` in the room's points.
    pub(crate) fn touch_server(&mut self, at: [f32; 2], drag: &Drag, tx: &mut Tx) {
        let time = self.touch_time(drag);
        match drag.phase {
            Phase::Down => {
                tx.blur();
                self.land_on_server(at, time);
                tx.wake_after(Duration::from_secs_f64(HOLD));
            }
            Phase::Move => self.drag_server(at, drag, time, tx),
            Phase::Up => self.lift_from_server(at, drag, time, tx),
        }
    }

    fn land_on_server(&mut self, at: [f32; 2], time: f64) {
        self.choose_nothing_on_server();
        let since = self.clock;
        let Some(on) = self.phone.server_mut() else {
            return;
        };
        // A finger that lands on a coast stops it, which is no tap.
        let caught = on.coast.take().is_some();
        on.touch = Some(Touch {
            mode: if caught { Mode::Scroll } else { Mode::Pending },
            since,
            at,
            used: [0.0; 2],
            rest: 0.0,
            past: 0.0,
            across: Across::new(time),
            down: Across::new(time),
        });
    }

    fn drag_server(&mut self, at: [f32; 2], drag: &Drag, time: f64, tx: &mut Tx) {
        let across = self.sideways(drag.dx, drag.window_point()[0] - drag.dx);
        let Some(touch) = self.phone.server_mut().and_then(|on| on.touch.as_mut()) else {
            return;
        };
        touch.at = at;
        touch.across.sample(drag.dx, time);
        touch.down.sample(drag.dy, time);
        if touch.mode == Mode::Pending && drag.dx.hypot(drag.dy) > SLOP {
            touch.mode = if drag.dy.abs() >= drag.dx.abs() {
                Mode::Scroll
            } else {
                across
            };
        }
        let mode = touch.mode;
        let by = [drag.dx - touch.used[0], drag.dy - touch.used[1]];
        if mode != Mode::Pending {
            touch.used = [drag.dx, drag.dy];
        }
        match mode {
            Mode::Pending | Mode::Nothing => {}
            Mode::Choose(from) => self.choose_on(from, at),
            Mode::Scroll => self.scroll_touched_server(at, by[1]),
            Mode::Slide => self.slide_server(by[0]),
            Mode::Page => {
                if !self.page_move(drag.dx, tx) {
                    tx.live_only();
                }
            }
            Mode::Pull => {
                if !self.pull_move(drag.dx, tx) {
                    tx.live_only();
                }
            }
        }
    }

    fn slide_server(&mut self, dx: f32) {
        let cell = self.server_cell();
        if let Some(on) = self.phone.server_mut()
            && let Some(pane) = &mut on.server.pane
        {
            pane.slide(dx, cell, on.room);
        }
    }

    /// A pointer event at a point of the room, where the program has it.
    fn pointer_on_server(
        &self,
        at: [f32; 2],
        action: MouseAction,
        button: MouseButton,
    ) -> Option<InputEvent> {
        let cell = self.server_cell();
        let on = self.phone.server()?;
        let lie = on.server.pane.as_ref()?.lie(cell, on.room)?;
        let scale = f64::from(self.metrics().scale);
        let [x, y] = lie.inside(at).map(|point| f64::from(point) * scale);
        let mods = keys::mods(Mods::default());
        Some(InputEvent::Mouse(MouseEvent {
            action,
            button,
            mods,
            x,
            y,
        }))
    }

    fn lift_from_server(&mut self, at: [f32; 2], drag: &Drag, time: f64, tx: &mut Tx) {
        let Some(mut touch) = self.phone.server_mut().and_then(|on| on.touch.take()) else {
            return;
        };
        touch.across.sample(drag.dx, time);
        touch.down.sample(drag.dy, time);
        let cancelled = drag.cancelled();
        match touch.mode {
            Mode::Pending if !cancelled => self.tap_server(at, tx),
            Mode::Choose(_) if cancelled => self.choose_nothing_on_server(),
            Mode::Choose(_) => self.copy_from_server(drag, tx),
            Mode::Scroll => {
                let speed = if cancelled {
                    0.0
                } else {
                    touch.down.velocity(time)
                };
                self.throw_server(at, touch.past, speed);
                tx.wake_after(Duration::ZERO);
            }
            Mode::Page if !cancelled => {
                tx.animated();
                self.page_release(&touch.across, time);
            }
            Mode::Pull | Mode::Page => {
                tx.animated();
                if cancelled {
                    self.settle_swipe();
                } else {
                    self.pull_release(&touch.across, time);
                }
            }
            Mode::Pending | Mode::Slide | Mode::Nothing => {}
        }
    }

    /// A tap opens a link. Else it is a click in a program that takes the
    /// pointer, and brings the keyboard up everywhere else.
    fn tap_server(&mut self, at: [f32; 2], tx: &mut Tx) {
        if self.follow_on_server(at, tx) {
            return;
        }
        let pane = self.server().and_then(|server| server.pane.as_ref());
        // A card has nothing to type into.
        let Some(seen) = pane.and_then(|pane| pane.seen()) else {
            return;
        };
        if seen.takes_pointer() {
            let click = [MouseAction::Press, MouseAction::Release]
                .map(|action| self.pointer_on_server(at, action, MouseButton::Left));
            let click: Vec<_> = click.into_iter().flatten().collect();
            self.give(What::Typing, self.place_of_server(), &click);
        } else {
            self.phone.keyboard = true;
        }
    }
}
