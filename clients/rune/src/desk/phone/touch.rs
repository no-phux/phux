//! One finger on a phone's terminal, as phone terminals answer it: a drag
//! scrolls and coasts on, a hold selects (or hands the drag to a program
//! that tracks the mouse), and a tap clicks, opens a link or brings the
//! keyboard back. Scrolling goes through the wheel's policy, so history,
//! alternate-screen pagers and programs with their own scrolling all follow
//! the finger. Sideways drags prefer a neighboring split, then page the
//! tabs/sessions. The leading edge opens Sessions; the trailing edge
//! also admits vertical split navigation without taking over scrollback.
//!
//! A hold is timed on the app clock: a frame polls before it delivers its
//! input, so a handler reads that frame's. A lift's speed is timed by the
//! touches themselves ([`Desk::touch_time`]).

use std::time::Duration;

use phux_client_runtime::engine::MouseMode;
use phux_protocol::ids::ResourceId;
use rune::{Drag, Mods, Phase, PointerButton, Tx};

use super::super::input::selection::Selected;
use super::super::mouse::Press;
use super::super::{Desk, NoticeKind};
use super::haptics::Feedback;
use super::swipe::Across;
use super::{spatial::Axis, swipe::EDGE};
use crate::links::Link;

/// How far a finger travels, in points, before its touch is a drag.
pub(super) const SLOP: f32 = 8.0;
/// A finger held still this long, in seconds, selects instead of scrolling.
pub(super) const HOLD: f64 = 0.35;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Within the slop and the hold: lifting here is a tap.
    Pending,
    Scroll,
    /// A local selection, by words.
    Select,
    /// A program that tracks the mouse has the press.
    Report,
    /// Sideways: pages to the neighbouring session.
    Page,
    /// The spatial camera follows a swipe to a neighboring split.
    Pane,
    /// Sideways from the left edge: pulls the Sessions drawer in.
    Pull,
}

#[derive(Debug, Clone)]
pub(crate) struct Touch {
    terminal: ResourceId,
    /// Where the finger landed and where it is, in the grid's points.
    origin: [f32; 2],
    at: [f32; 2],
    /// When the finger landed, on the app clock.
    since: f64,
    mode: Mode,
    /// Vertical travel already scrolled.
    scrolled: f32,
    /// How far past history's top it has dragged (`overscroll.rs`).
    pub(super) over: f32,
    /// It landed in the left edge's zone, where a sideways drag pulls the
    /// drawer rather than paging sessions.
    leading_edge: bool,
    trailing_edge: bool,
    /// Sideways travel and speed, for paging and the drawer.
    pub(super) across: Across,
    /// Vertical travel and speed, for a scroll's coast.
    down: Across,
    /// The link a hold selected whole.
    link: Option<Link>,
}

/// A tap or a hold's own click: selection by words suits a fingertip.
const WORDS: u32 = 2;

fn press(phase: Phase, [x, y]: [f32; 2], clicks: u32) -> Press {
    Press {
        phase,
        x,
        y,
        clicks,
        mods: Mods::default(),
        button: PointerButton::Primary,
    }
}

impl Desk {
    pub(super) fn tracks_mouse(&self, terminal: &ResourceId) -> bool {
        self.mouse_mode(terminal) != MouseMode::None
    }

    /// One step of the primary finger over the focused terminal: `step` in
    /// its grid's points, `drag` in Rune's gesture coordinates.
    pub fn phone_touch(&mut self, terminal: &ResourceId, step: &Press, drag: &Drag, tx: &mut Tx) {
        let at = [step.x, step.y];
        let travel = [drag.dx, drag.dy];
        let time = self.touch_time(drag);
        match step.phase {
            Phase::Down => self.touch_down(terminal, at, drag, time, tx),
            Phase::Move => self.touch_move(terminal, at, travel, time, tx),
            Phase::Up => self.touch_up(terminal, at, travel, (time, drag.cancelled()), tx),
        }
    }

    fn touch_down(
        &mut self,
        terminal: &ResourceId,
        at: [f32; 2],
        drag: &Drag,
        time: f64,
        tx: &mut Tx,
    ) {
        self.focus_pane(terminal);
        // Records a link under the finger; a phone opens it on a tap.
        self.press_link(terminal, Phase::Down, at[0], at[1], false, tx);
        let clock = self.clock;
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        // A finger that lands on a coast catches it; that is not a tap.
        let caught = phone.fling.take().is_some();
        phone.touch = Some(Touch {
            terminal: terminal.clone(),
            origin: at,
            at,
            since: clock,
            mode: if caught { Mode::Scroll } else { Mode::Pending },
            scrolled: 0.0,
            over: 0.0,
            leading_edge: drag.window_point()[0] <= EDGE,
            trailing_edge: drag.w - drag.x <= EDGE,
            across: Across::new(time),
            down: Across::new(time),
            link: None,
        });
        tx.wake_after(Duration::from_secs_f64(HOLD));
    }

    fn touch_move(
        &mut self,
        terminal: &ResourceId,
        at: [f32; 2],
        travel: [f32; 2],
        time: f64,
        tx: &mut Tx,
    ) {
        let claimed = self.claim_touch(terminal, travel);
        let Some(touch) = self.phone.as_mut().and_then(|p| p.touch.as_mut()) else {
            return;
        };
        if &touch.terminal != terminal {
            return;
        }
        touch.at = at;
        // Rune lifts as a last move, then the release, in one frame
        // (`Across::still`): that move must not land the release at once.
        let still = matches!(touch.mode, Mode::Page | Mode::Pull | Mode::Pane)
            && touch.across.still(travel[0])
            && touch.down.still(travel[1]);
        touch.across.sample(travel[0], time);
        touch.down.sample(travel[1], time);
        // The page, the drawer and the canvas follow through live values:
        // the view runs only when what it shows changes.
        let mode = touch.mode;
        let shape = match mode {
            Mode::Scroll => {
                let dy = travel[1] - touch.scrolled;
                touch.scrolled = travel[1];
                return self.scroll_touch(terminal, at, dy);
            }
            Mode::Select => {
                let link = touch.link.clone();
                let at = self.held_link_end(terminal, link.as_ref(), at);
                let step = press(Phase::Move, at, WORDS);
                self.track_drag(terminal, &step, tx);
                self.select(terminal, Phase::Move, at[0], at[1], WORDS);
                return;
            }
            Mode::Report => return self.pointer(terminal, &press(Phase::Move, at, 1), tx),
            Mode::Pending => return,
            Mode::Page => self.page_move(travel[0], tx),
            Mode::Pane => self.move_pane_swipe(travel) | claimed,
            Mode::Pull => self.pull_move(travel[0], tx),
        };
        // A drawer or a peek mounting under the finger is where the finger
        // has it; the canvas's map fades in as a swipe toward a split starts.
        if still || (shape && mode == Mode::Pane) {
            tx.animated();
        } else if !shape {
            tx.live_only();
        }
    }

    /// Lock the first deliberate movement to one owner until the finger
    /// lifts. True when this movement did.
    fn claim_touch(&mut self, terminal: &ResourceId, travel: [f32; 2]) -> bool {
        let Some(touch) = self.phone.as_ref().and_then(|p| p.touch.as_ref()) else {
            return false;
        };
        if &touch.terminal != terminal
            || touch.mode != Mode::Pending
            || travel[0].hypot(travel[1]) <= SLOP
        {
            return false;
        }
        let axis = Axis::of(travel);
        let (leading, trailing) = (touch.leading_edge, touch.trailing_edge);
        let mode = self.first_drag_mode(axis, travel, leading, trailing);
        if let Some(touch) = self.phone.as_mut().and_then(|p| p.touch.as_mut()) {
            touch.mode = mode;
        }
        true
    }

    fn first_drag_mode(
        &mut self,
        axis: Axis,
        travel: [f32; 2],
        leading: bool,
        trailing: bool,
    ) -> Mode {
        match (axis, leading, trailing) {
            (Axis::Horizontal, true, _) if travel[0] > 0.0 => Mode::Pull,
            (Axis::Horizontal, _, _) | (Axis::Vertical, _, true)
                if self.begin_pane_swipe(axis, travel) =>
            {
                Mode::Pane
            }
            (Axis::Horizontal, _, _) => Mode::Page,
            (Axis::Vertical, _, _) => Mode::Scroll,
        }
    }

    fn touch_up(
        &mut self,
        terminal: &ResourceId,
        at: [f32; 2],
        travel: [f32; 2],
        (time, cancelled): (f64, bool),
        tx: &mut Tx,
    ) {
        let Some(mut touch) = self.phone.as_mut().and_then(|p| p.touch.take()) else {
            return;
        };
        if &touch.terminal != terminal {
            return;
        }
        // The lift is the speed's last sample, at its own time.
        touch.across.sample(travel[0], time);
        touch.down.sample(travel[1], time);
        if matches!(touch.mode, Mode::Page | Mode::Pull) {
            // The finger hands the page or drawer to its spring.
            tx.animated();
        }
        match (touch.mode, cancelled) {
            (Mode::Pending, false) => self.tap(terminal, at, tx),
            (Mode::Scroll, false) => {
                if !self.release_stretch(touch.over, touch.down.velocity(time)) {
                    self.release_scroll(touch.terminal.clone(), at, &touch.down, time);
                }
                tx.wake_after(Duration::ZERO);
            }
            (Mode::Select, false) => {
                let end = self.held_link_end(terminal, touch.link.as_ref(), at);
                self.track_drag(terminal, &press(Phase::Up, end, WORDS), tx);
                self.select(terminal, Phase::Up, end[0], end[1], WORDS);
                self.copy_touched(terminal, at, tx);
            }
            (Mode::Report, false) => {
                self.pointer(terminal, &press(Phase::Up, at, 1), tx);
            }
            (Mode::Page, false) => self.page_release(&touch.across, time),
            (Mode::Pull, false) => self.pull_release(&touch.across, time),
            (Mode::Pane, _) => {
                tx.animated();
                let speed = [touch.across.velocity(time), touch.down.velocity(time)];
                self.end_pane_swipe(travel, cancelled, speed);
            }
            (Mode::Select, true) => self.end_drag(),
            (Mode::Report, true) => self.release_capture(),
            (Mode::Page | Mode::Pull, true) => self.settle_swipe(),
            (Mode::Scroll, true) => {
                self.release_stretch(touch.over, 0.0);
            }
            (Mode::Pending, true) => {}
        }
        if touch.mode != Mode::Pending || cancelled {
            // Whatever else the gesture became, it was not a link's tap.
            self.forget_link_tap();
        }
    }

    /// A tap: the link under it, else a click for a program that tracks the
    /// mouse, else a plain click that clears the selection and brings the
    /// keyboard back.
    fn tap(&mut self, terminal: &ResourceId, at: [f32; 2], tx: &mut Tx) {
        if self.press_link(terminal, Phase::Up, at[0], at[1], false, tx) {
            return;
        }
        let tracked = self.tracks_mouse(terminal);
        if self.active_composer().is_some() {
            self.close_composer(tx);
        }
        self.pointer(terminal, &press(Phase::Down, at, 1), tx);
        self.pointer(terminal, &press(Phase::Up, at, 1), tx);
        if !tracked && let Some(phone) = self.phone.as_mut() {
            phone.keyboard = true;
        }
    }

    /// A finished selection goes to the clipboard: a phone has no ⌘C. The
    /// lift offers Paste beside it, as a phone's text does; a hold on blank
    /// cells only offers it.
    fn copy_touched(&mut self, terminal: &ResourceId, at: [f32; 2], tx: &mut Tx) {
        self.offer_paste(terminal, at);
        if !matches!(self.selected(), Selected::Text(_)) {
            return;
        }
        self.copy(tx);
        self.say(NoticeKind::Info, "Copied");
        self.phone_feedback(Feedback::Copied, tx);
    }

    /// Ask the native host for its Paste menu at `at`, in `terminal`'s grid
    /// points. Rune's host has no such menu to ask: the key bar's paste
    /// stands in, as on the desktop's phone.
    fn offer_paste(&mut self, terminal: &ResourceId, [x, y]: [f32; 2]) {
        let Some(&[left, top]) = self.connection.origins.get(terminal) else {
            return;
        };
        if !self.native_chrome() {
            return;
        }
        if let Some(native) = self.native.as_mut() {
            native.paste_menu = Some([left + x, top + y]);
        }
    }

    /// The gesture's clockwork, once a poll: a hold coming due, and a
    /// coast. True when the screen moved.
    pub(in crate::desk) fn phone_touch_tick(&mut self, tx: &mut Tx) -> bool {
        let landed = self.land_swipe(tx);
        self.time_touch(tx);
        self.pad_tick(tx);
        let lesson = self.lessons_tick(tx);
        self.settle_pinch(tx);
        landed | lesson | self.coast(tx)
    }

    fn time_touch(&mut self, tx: &mut Tx) {
        let clock = self.clock;
        if self.touch_lost() {
            return self.phone_interrupted();
        }
        let Some(touch) = self.phone.as_ref().and_then(|p| p.touch.as_ref()) else {
            return;
        };
        let since = touch.since;
        if touch.mode != Mode::Pending {
            return;
        }
        if clock - since >= HOLD {
            self.hold(tx);
        } else {
            tx.wake_after(Duration::from_secs_f64(HOLD - (clock - since)));
        }
    }

    /// Whether a finger is carrying the page, the drawer or the canvas
    /// through live values.
    pub fn phone_finger_carries(&self) -> bool {
        let touch = self.phone.as_ref().and_then(|p| p.touch.as_ref());
        touch.is_some_and(|t| matches!(t.mode, Mode::Page | Mode::Pull | Mode::Pane))
    }

    /// Whether a finger or a coast is moving the terminal now: a native
    /// host keeps its display link running while one does, so each step
    /// lands on a vsync rather than on a timer that misses them.
    pub fn phone_driving_frames(&self) -> bool {
        let Some(phone) = self.phone.as_ref() else {
            return false;
        };
        let dragging = phone.touch.as_ref().is_some_and(|touch| {
            matches!(
                touch.mode,
                Mode::Scroll | Mode::Page | Mode::Pull | Mode::Pane
            )
        });
        #[cfg(feature = "line2")]
        let dragging = dragging || self.two_moves();
        dragging || phone.fling.is_some()
    }

    /// Whether the finger's release can no longer arrive: its pane is not
    /// the one on screen, or a modal took the pointer. Rune drops such a
    /// press without a word, and a hold must not fire for a finger that
    /// is gone.
    fn touch_lost(&self) -> bool {
        let Some(touch) = self.phone.as_ref().and_then(|p| p.touch.as_ref()) else {
            return false;
        };
        let shown = self.shown_resource();
        shown != Some(&touch.terminal)
            || self.phone_content_blocked()
            || (touch.mode == Mode::Pane && self.pane_swipe_blocked())
    }

    /// End whatever the finger was doing, as a cancelled release would: the
    /// app left the foreground with it down, or its release was lost.
    pub(crate) fn phone_interrupted(&mut self) {
        if let Some(phone) = &mut self.phone {
            phone.dismiss.interrupt();
        }
        // A system menu can't outlive its touch; Rune's drawn one stays.
        if self.native_chrome() {
            self.close_phone_menu();
        }
        self.stop_coast();
        let Some(touch) = self.phone.as_mut().and_then(|p| p.touch.take()) else {
            return;
        };
        match touch.mode {
            Mode::Select => self.end_drag(),
            Mode::Report => self.release_capture(),
            Mode::Page | Mode::Pull => self.settle_swipe(),
            Mode::Pane => self.end_pane_swipe([0.0; 2], true, [0.0; 2]),
            // A grid stretched past history's top springs back from rest.
            Mode::Scroll => {
                self.release_stretch(touch.over, 0.0);
            }
            Mode::Pending => {}
        }
        self.forget_link_tap();
    }

    /// The finger stayed put: a program that tracks the mouse gets the
    /// press (⇧ keeps it local, as on a desktop); otherwise a selection
    /// begins on the word under it.
    fn hold(&mut self, tx: &mut Tx) {
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        let Some(touch) = phone.touch.as_mut() else {
            return;
        };
        let (terminal, at) = (touch.terminal.clone(), touch.origin);
        let local = phone.shift || !self.tracks_mouse(&terminal);
        let mode = if local { Mode::Select } else { Mode::Report };
        if let Some(touch) = self.phone.as_mut().and_then(|p| p.touch.as_mut()) {
            touch.mode = mode;
        }
        self.forget_link_tap();
        if local {
            // A word stops at a colon, so a URL's would lose its scheme: a
            // hold on a link selects its cells, from its first to its last.
            let link = self.link_at(&terminal, at[0], at[1]);
            let from = link.as_ref().map_or(at, |link| self.link_cell(link, false));
            let clicks = if link.is_some() { 1 } else { WORDS };
            let step = press(Phase::Down, from, clicks);
            self.track_drag(&terminal, &step, tx);
            self.select(&terminal, Phase::Down, from[0], from[1], clicks);
            if let Some(link) = link {
                let end = self.link_cell(&link, true);
                self.select(&terminal, Phase::Move, end[0], end[1], WORDS);
                if let Some(touch) = self.phone.as_mut().and_then(|p| p.touch.as_mut()) {
                    touch.link = Some(link);
                }
            }
        } else {
            self.pointer(&terminal, &press(Phase::Down, at, 1), tx);
        }
        self.phone_feedback(Feedback::Hold, tx);
    }

    /// Just inside `link`'s first cell's leading edge, or its last cell's
    /// trailing edge when `last`, in grid points.
    fn link_cell(&self, link: &Link, last: bool) -> [f32; 2] {
        let m = self.metrics();
        let span = if last {
            link.spans.last()
        } else {
            link.spans.first()
        };
        let (row, col) = span.map_or((0, 0), |&(row, first, end)| {
            (row, if last { end.saturating_sub(1) } else { first })
        });
        let inset = if last { 0.9 } else { 0.1 };
        [
            (f32::from(col) + inset) * m.cell_w,
            (f32::from(row) + 0.5) * m.cell_h,
        ]
    }

    /// Where a held selection drags to: the held link's end while the
    /// finger is still on that link, so the link stays whole.
    fn held_link_end(&self, terminal: &ResourceId, link: Option<&Link>, at: [f32; 2]) -> [f32; 2] {
        match link {
            Some(link) if self.link_at(terminal, at[0], at[1]).as_ref() == Some(link) => {
                self.link_cell(link, true)
            }
            _ => at,
        }
    }
}
