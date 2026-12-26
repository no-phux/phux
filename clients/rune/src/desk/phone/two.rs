//! A computer over protocol 2 on the phone: what typing, a finger and the
//! clock do to it. What it is, is in [`crate::two`].
//!
//! The view of 1.x has the same gestures with its own terminals under them
//! (`touch.rs`, `coast.rs`). Here they move one picture ([`Pane::scroll`]),
//! which may also be larger than the phone.
//!
//! [`Pane::scroll`]: crate::two::pane::Pane::scroll

use std::time::Duration;

use phux_client_core::keys::key_events_for_text;
use phux_client_runtime::Target;
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::PhysicalKey;
use phux_protocol::input::mouse::{MouseAction, MouseButton, MouseEvent};
use phux_protocol::input::paste::{PasteEvent, PasteTrust};
use phux_protocol::v2 as wire;
use rune::{Drag, Mods, Phase, Tx};

use super::super::input::paste::paste_needs_confirmation;
use super::super::{Desk, NoticeKind, Pending};
use super::coast::{FLING_MIN, FLING_STOP, FRAME, FRICTION, FRICTION_PROGRAM, MAX_STEP};
use super::swipe::{Across, EDGE, rubber};
use super::touch::SLOP;
use crate::keys::{self, Typed};
use crate::num;
use crate::two::{Turn, Two};

/// How long the room must keep its size before the server hears of it, in
/// seconds: a keyboard on its way up is one change, not twenty.
const RESTS: f64 = 0.12;

/// A computer over protocol 2, and the finger on it.
#[derive(Debug)]
pub(crate) struct OnPhone {
    pub(crate) two: Two,
    /// Where it is looked for. A test has none.
    pub(crate) target: Option<Target>,
    /// Set while the view of 1.x is on the screen.
    pub(crate) aside: Option<Aside>,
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
    /// It moves a picture that is wider than the phone.
    Slide,
    /// It pulls the list of sessions in.
    Pull,
    /// Nothing more.
    Nothing,
}

#[derive(Debug)]
struct Touch {
    mode: Mode,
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
    pub(crate) const fn new(two: Two) -> Self {
        Self {
            two,
            target: None,
            aside: None,
            room: [0.0; 2],
            size: None,
            next: None,
            touch: None,
            coast: None,
            theme: None,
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
    pub(crate) fn show_two(&mut self, two: Two) {
        self.two = Some(Box::new(OnPhone::new(two)));
    }

    /// The computer over protocol 2 while that is on the screen.
    pub(crate) fn on_two(&self) -> Option<&OnPhone> {
        self.two.as_deref().filter(|on| on.aside.is_none())
    }

    /// The computer on screen, if it speaks protocol 2.
    pub(crate) fn two(&self) -> Option<&Two> {
        Some(&self.on_two()?.two)
    }

    /// What there is new from it. True when the screen is another.
    pub(in crate::desk) fn poll_two(&mut self, tx: &mut Tx) -> bool {
        self.choose_version();
        let Some(mut on) = self.two.take() else {
            return false;
        };
        self.dress_two(&mut on);
        let shows = on.aside.is_none();
        if shows
            && on.room[1] > 1.0
            && let Some(left) = on.settle_size(self.two_size(on.room), self.clock)
        {
            tx.wake_after(Duration::from_secs_f64(left));
        }
        on.two.set_seen(self.focused && shows);
        let turn = on.two.poll(on.size.as_ref().filter(|_| shows));
        self.two = Some(on);
        let coasted = self.coast_two(tx);
        self.took_turn(turn) | coasted
    }

    /// Give the picture the colors of the theme that is chosen.
    fn dress_two(&self, on: &mut OnPhone) {
        let theme = Some(self.terminal_theme());
        let Some(pane) = &mut on.two.pane else {
            on.theme = None;
            return;
        };
        if on.theme != theme && pane.dress(theme.as_ref()) {
            on.theme = theme;
        }
    }

    /// Say what a turn brought, and have its picture ready to paint.
    pub(crate) fn took_turn(&mut self, turn: Turn) -> bool {
        for refused in turn.refused {
            self.say(NoticeKind::Error, refused);
        }
        if let Some(on) = &mut self.two {
            if turn.moved {
                on.touch = None;
                on.coast = None;
                on.theme = None;
            }
            if let Some(pane) = &mut on.two.pane {
                pane.draw();
            }
        }
        turn.changed
    }

    fn two_size(&self, room: [f32; 2]) -> wire::Size {
        let metrics = self.metrics();
        let (width, height) = metrics.fit(room);
        wire::Size {
            width: width.into(),
            height: height.into(),
            unit: wire::Open::Known(wire::SizeUnit::Cells),
            cell: Some(metrics.cell_px()),
        }
    }

    fn two_cell(&self) -> [f32; 2] {
        let metrics = self.metrics();
        [metrics.cell_w, metrics.cell_h]
    }

    /// Typing goes to the computer over protocol 2 while that is on screen.
    /// False when it is not.
    pub(in crate::desk) fn type_into_two(&mut self, typed: &Typed) -> bool {
        let events: Vec<_> = match typed {
            Typed::Text(text) => key_events_for_text(text),
            Typed::Key(event) => vec![event.clone()],
        };
        self.put_into_two(&events.into_iter().map(InputEvent::Key).collect::<Vec<_>>())
    }

    pub(in crate::desk) fn paste_into_two(&mut self, text: &str) -> bool {
        let data = text.as_bytes().to_vec();
        let trust = PasteTrust::Untrusted;
        self.put_into_two(&[InputEvent::Paste(PasteEvent { trust, data })])
    }

    /// The person put something in: they look at where it goes from now on.
    fn put_into_two(&mut self, events: &[InputEvent]) -> bool {
        let on = self.two.as_mut().filter(|on| on.aside.is_none());
        let Some(on) = on else {
            return false;
        };
        on.coast = None;
        if let Some(pane) = &mut on.two.pane
            && pane.come_back()
        {
            pane.draw();
        }
        let refused = on.two.put(events).err();
        if let Some(why) = refused {
            self.say(NoticeKind::Error, why);
        }
        true
    }

    /// One step of the finger on the picture, `at` in the room's points.
    pub(crate) fn touch_two(&mut self, at: [f32; 2], drag: &Drag, tx: &mut Tx) {
        let time = self.touch_time(drag);
        match drag.phase {
            Phase::Down => {
                tx.blur();
                self.land_on_two(time);
            }
            Phase::Move => self.drag_two(at, drag, time, tx),
            Phase::Up => self.lift_from_two(at, drag, time, tx),
        }
    }

    fn land_on_two(&mut self, time: f64) {
        let Some(on) = &mut self.two else { return };
        // A finger that lands on a coast stops it, which is no tap.
        let caught = on.coast.take().is_some();
        on.touch = Some(Touch {
            mode: if caught { Mode::Scroll } else { Mode::Pending },
            used: [0.0; 2],
            rest: 0.0,
            past: 0.0,
            across: Across::new(time),
            down: Across::new(time),
        });
    }

    fn drag_two(&mut self, at: [f32; 2], drag: &Drag, time: f64, tx: &mut Tx) {
        let is_wide = self.two_is_wide();
        let Some(touch) = self.two.as_mut().and_then(|on| on.touch.as_mut()) else {
            return;
        };
        touch.across.sample(drag.dx, time);
        touch.down.sample(drag.dy, time);
        if touch.mode == Mode::Pending && drag.dx.hypot(drag.dy) > SLOP {
            let from_edge = drag.window_point()[0] - drag.dx <= EDGE;
            touch.mode = if drag.dy.abs() >= drag.dx.abs() {
                Mode::Scroll
            } else if from_edge && drag.dx > 0.0 {
                Mode::Pull
            } else if is_wide {
                Mode::Slide
            } else {
                Mode::Nothing
            };
        }
        let mode = touch.mode;
        let by = [drag.dx - touch.used[0], drag.dy - touch.used[1]];
        if mode != Mode::Pending {
            touch.used = [drag.dx, drag.dy];
        }
        match mode {
            Mode::Pending | Mode::Nothing => {}
            Mode::Scroll => self.scroll_touched_two(at, by[1]),
            Mode::Slide => self.slide_two(by[0]),
            Mode::Pull => {
                if !self.pull_move(drag.dx, tx) {
                    tx.live_only();
                }
            }
        }
    }

    fn two_is_wide(&self) -> bool {
        let cell = self.two_cell();
        let on = self.two.as_ref();
        let lie = on.and_then(|on| on.two.pane.as_ref()?.lie(cell, on.room));
        lie.is_some_and(|lie| lie.is_wide())
    }

    fn slide_two(&mut self, dx: f32) {
        let cell = self.two_cell();
        if let Some(on) = &mut self.two
            && let Some(pane) = &mut on.two.pane
        {
            pane.slide(dx, cell, on.room);
        }
    }

    /// A finger scrolls. Past the oldest line the picture stretches after
    /// it, and gives that back first.
    fn scroll_touched_two(&mut self, at: [f32; 2], dy: f32) {
        let touch = self.two.as_mut().and_then(|on| on.touch.as_mut());
        let Some(touch) = touch else { return };
        let past = (touch.past + dy).max(0.0);
        if touch.past > 0.0 {
            let left = dy - (past - touch.past);
            touch.past = past;
            self.stretch_two(past);
            if left != 0.0 {
                self.scroll_two(at, left);
            }
            return;
        }
        let over = self.scroll_two(at, dy);
        if over > 0.0
            && let Some(touch) = self.two.as_mut().and_then(|on| on.touch.as_mut())
        {
            touch.past = over;
            self.stretch_two(over);
        }
    }

    fn stretch_two(&self, past: f32) {
        let room = self.two.as_ref().map_or(1.0, |on| on.room[1].max(1.0));
        if let Some(phone) = &self.phone {
            phone.follow.overscroll.snap([0.0, rubber(past, room)]);
        }
    }

    /// Move down by `dy` points: the program's own scrolling where it has
    /// one, else what was there before. How far it went past the oldest line.
    fn scroll_two(&mut self, at: [f32; 2], dy: f32) -> f32 {
        if self.two_scrolls_itself() {
            self.scroll_in_program(at, dy);
            return 0.0;
        }
        let cell = self.two_cell();
        let Some(on) = &mut self.two else { return 0.0 };
        let Some(pane) = &mut on.two.pane else {
            return 0.0;
        };
        let moved = pane.scroll(dy, cell, on.room);
        pane.draw();
        if let Some(up) = moved.up {
            on.two.computer.say(up);
        }
        moved.past
    }

    /// Whether its program has the screen to itself, or takes the pointer.
    fn two_scrolls_itself(&self) -> bool {
        let pane = self.two().and_then(|two| two.pane.as_ref());
        let seen = pane.and_then(|pane| pane.seen());
        seen.is_some_and(|seen| seen.takes_pointer() || seen.wheel_is_arrows())
    }

    /// Lines of a drag as what a wheel is to the program: its own events, or
    /// arrow keys.
    fn scroll_in_program(&mut self, at: [f32; 2], dy: f32) {
        let line = self.two_cell()[1];
        let Some(on) = &mut self.two else { return };
        let rest = match (&mut on.touch, &mut on.coast) {
            (Some(touch), _) => &mut touch.rest,
            (None, Some(coast)) => &mut coast.rest,
            (None, None) => return,
        };
        *rest += dy;
        let steps = (*rest / line).trunc();
        *rest -= steps * line;
        if steps == 0.0 {
            return;
        }
        let takes_pointer = on.two.pane.as_ref().and_then(|pane| pane.seen());
        let event = if takes_pointer.is_some_and(|seen| seen.takes_pointer()) {
            let up = steps > 0.0;
            let button = if up {
                MouseButton::Four
            } else {
                MouseButton::Five
            };
            self.pointer_on_two(at, MouseAction::Press, button)
        } else {
            let up = steps > 0.0;
            let key = if up {
                PhysicalKey::ArrowUp
            } else {
                PhysicalKey::ArrowDown
            };
            Some(InputEvent::Key(keys::pressed(key)))
        };
        let Some(event) = event else { return };
        let events = vec![event; usize::from(num::sat_u16(steps.abs()))];
        if let Some(on) = &mut self.two {
            // What a program did not get of a wheel is not worth a word.
            let _ = on.two.put(&events);
        }
    }

    /// A pointer event at a point of the room, where the program has it.
    fn pointer_on_two(
        &self,
        at: [f32; 2],
        action: MouseAction,
        button: MouseButton,
    ) -> Option<InputEvent> {
        let cell = self.two_cell();
        let on = self.two.as_ref()?;
        let lie = on.two.pane.as_ref()?.lie(cell, on.room)?;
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

    fn lift_from_two(&mut self, at: [f32; 2], drag: &Drag, time: f64, tx: &mut Tx) {
        let Some(mut touch) = self.two.as_mut().and_then(|on| on.touch.take()) else {
            return;
        };
        touch.across.sample(drag.dx, time);
        touch.down.sample(drag.dy, time);
        let cancelled = drag.cancelled();
        match touch.mode {
            Mode::Pending if !cancelled => self.tap_two(at),
            Mode::Scroll => {
                let speed = if cancelled {
                    0.0
                } else {
                    touch.down.velocity(time)
                };
                self.throw_two(at, touch.past, speed);
                tx.wake_after(Duration::ZERO);
            }
            Mode::Pull => {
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

    /// A tap is a click in a program that takes the pointer, and brings the
    /// keyboard up everywhere else.
    fn tap_two(&mut self, at: [f32; 2]) {
        let pane = self.two().and_then(|two| two.pane.as_ref());
        let takes = pane.and_then(|pane| pane.seen());
        if takes.is_some_and(|seen| seen.takes_pointer()) {
            let click = [MouseAction::Press, MouseAction::Release]
                .map(|action| self.pointer_on_two(at, action, MouseButton::Left));
            let click: Vec<_> = click.into_iter().flatten().collect();
            self.put_into_two(&click);
        } else if let Some(phone) = &mut self.phone {
            phone.keyboard = true;
        }
    }

    /// Let a scroll go on by itself, or a stretched picture back.
    fn throw_two(&mut self, at: [f32; 2], past: f32, speed: f32) {
        if self.release_stretch(past, speed) || speed.abs() < FLING_MIN {
            return;
        }
        let since = self.clock;
        if let Some(on) = &mut self.two {
            on.coast = Some(Coast {
                at,
                speed,
                since,
                rest: 0.0,
            });
        }
    }

    fn coast_two(&mut self, tx: &mut Tx) -> bool {
        let clock = self.clock;
        let Some(coast) = self.two.as_ref().and_then(|on| on.coast) else {
            return false;
        };
        let friction = if self.two_scrolls_itself() {
            FRICTION_PROGRAM
        } else {
            FRICTION
        };
        let passed = num::narrow((clock - coast.since).clamp(0.0, MAX_STEP));
        let past = self.scroll_two(coast.at, coast.speed * passed);
        if past > 0.0 {
            self.bounce_at(coast.speed);
        }
        let speed = coast.speed * (-friction * passed).exp();
        let goes_on = speed.abs() >= FLING_STOP && past <= 0.0;
        if goes_on {
            tx.wake_after(FRAME);
        }
        if let Some(on) = &mut self.two {
            on.coast = on.coast.filter(|_| goes_on).map(|coast| Coast {
                speed,
                since: clock,
                ..coast
            });
        }
        passed > 0.0
    }

    /// Whether a finger or its coast moves the picture.
    pub(super) fn two_moves(&self) -> bool {
        self.two.as_ref().is_some_and(|on| {
            let scrolls = |touch: &Touch| touch.mode != Mode::Pending;
            on.coast.is_some() || on.touch.as_ref().is_some_and(scrolls)
        })
    }
}

// Pasting: the clipboard is the system's to give, and what breaks lines in a
// program that would run them is asked about first, as in the view of 1.x.
impl Desk {
    /// The person asked to paste.
    pub(in crate::desk) fn ask_paste_for_two(&mut self, tx: &mut Tx) {
        if !self.pastes_allowed() {
            return;
        }
        if let Some(native) = &mut self.native {
            native.paste_requested = true;
            return;
        }
        let block = self.two().and_then(|two| Some(two.pane.as_ref()?.block));
        tx.read_clipboard(move |desk: &mut Self, content, _| {
            let now = desk.two().and_then(|two| Some(two.pane.as_ref()?.block));
            if now == block {
                desk.paste_for_two(content.text());
            }
        });
    }

    /// Text for the block on screen.
    pub(in crate::desk) fn paste_for_two(&mut self, text: &str) {
        let pane = self.two().and_then(|two| two.pane.as_ref());
        let Some(pane) = pane.filter(|_| !text.is_empty()) else {
            return;
        };
        let named = pane.frame.as_ref().map(|frame| frame.terminal_id.clone());
        match named {
            Some(id) if paste_needs_confirmation(pane.brackets_pastes(), text) => {
                self.pending = Some(Pending::Paste(id, text.to_owned()));
            }
            _ => {
                self.paste_into_two(text);
            }
        }
    }
}
