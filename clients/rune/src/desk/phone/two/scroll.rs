//! Scrolling with a finger, and what goes on when it left: through the lines
//! from before, or as a wheel to a program that scrolls itself.

use phux_client_core::shown::Picture;
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::PhysicalKey;
use phux_protocol::input::mouse::{MouseAction, MouseButton};
use rune::Tx;

use super::{Coast, Mode, Touch};
use crate::desk::Desk;
use crate::desk::phone::Phone;
use crate::desk::phone::coast::{
    FLING_MIN, FLING_STOP, FRAME, FRICTION, FRICTION_PROGRAM, MAX_STEP,
};
use crate::desk::phone::swipe::rubber;
use crate::keys;
use crate::num;
use crate::two::given::What;

impl Desk {
    /// A finger scrolls. Past the oldest line the picture stretches after
    /// it, and gives that back first.
    pub(super) fn scroll_touched_two(&mut self, at: [f32; 2], dy: f32) {
        let touch = self
            .phone
            .as_mut()
            .and_then(Phone::two_mut)
            .and_then(|on| on.touch.as_mut());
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
            && let Some(touch) = self
                .phone
                .as_mut()
                .and_then(Phone::two_mut)
                .and_then(|on| on.touch.as_mut())
        {
            touch.past = over;
            self.stretch_two(over);
        }
    }

    fn stretch_two(&self, past: f32) {
        let room = self
            .phone
            .as_ref()
            .and_then(Phone::two)
            .map_or(1.0, |on| on.room[1].max(1.0));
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
        let Some(on) = self.phone.as_mut().and_then(Phone::two_mut) else {
            return 0.0;
        };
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
        let Some(on) = self.phone.as_mut().and_then(Phone::two_mut) else {
            return;
        };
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
        let seen = on.two.pane.as_ref().and_then(|pane| pane.seen());
        let up = steps > 0.0;
        let event = if seen.is_some_and(Picture::takes_pointer) {
            let button = if up {
                MouseButton::Four
            } else {
                MouseButton::Five
            };
            self.pointer_on_two(at, MouseAction::Press, button)
        } else {
            let key = if up {
                PhysicalKey::ArrowUp
            } else {
                PhysicalKey::ArrowDown
            };
            Some(InputEvent::Key(keys::pressed(key)))
        };
        let Some(event) = event else { return };
        let events = vec![event; usize::from(num::sat_u16(steps.abs()))];
        let to = self.place_of_two();
        if let Some(on) = self.phone.as_mut().and_then(Phone::two_mut) {
            // Not something the person put in, which would end its coast.
            on.two.put(What::Scroll, to, &events);
        }
    }

    /// Let a scroll go on by itself, or a stretched picture back.
    pub(super) fn throw_two(&mut self, at: [f32; 2], past: f32, speed: f32) {
        if self.release_stretch(past, speed) || speed.abs() < FLING_MIN {
            return;
        }
        let since = self.clock;
        if let Some(on) = self.phone.as_mut().and_then(Phone::two_mut) {
            on.coast = Some(Coast {
                at,
                speed,
                since,
                rest: 0.0,
            });
        }
    }

    pub(super) fn coast_two(&mut self, tx: &mut Tx) -> bool {
        let clock = self.clock;
        let Some(coast) = self
            .phone
            .as_ref()
            .and_then(Phone::two)
            .and_then(|on| on.coast)
        else {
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
        if let Some(on) = self.phone.as_mut().and_then(Phone::two_mut) {
            on.coast = on.coast.filter(|_| goes_on).map(|coast| Coast {
                speed,
                since: clock,
                ..coast
            });
        }
        passed > 0.0
    }

    /// Whether a finger or its coast moves the picture.
    pub(in crate::desk::phone) fn two_moves(&self) -> bool {
        self.phone.as_ref().and_then(Phone::two).is_some_and(|on| {
            let scrolls = |touch: &Touch| touch.mode != Mode::Pending;
            on.coast.is_some() || on.touch.as_ref().is_some_and(scrolls)
        })
    }
}
