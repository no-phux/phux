//! Hands on a screen, or on a window.

use std::io::{Error, Result};
use std::time::{Duration, Instant};

use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton, EventField,
    ScrollEventUnit,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::CGPoint;
use phux_protocol::input::key::ModSet;

use super::{Does, Place, Target, place, window};
use crate::mac::keys::Act;
use crate::mac::{allowed, desktop, tree};

/// A program needs a moment until it is in front.
const COMES_WITHIN: Duration = Duration::from_millis(150);
/// How long it is waited for that.
const GIVES_UP: Duration = Duration::from_secs(1);
/// Two clicks within this time and place are one double click.
const TWICE_WITHIN: Duration = Duration::from_millis(400);

/// The hands, on a thread of their own: a Mac takes its time.
pub(super) struct Hands {
    target: Target,
    /// Where it was when a button went down.
    place: Option<Place>,
    at: (f64, f64),
    held: ModSet,
    /// Which button is down.
    button: Option<u32>,
    /// When and where it was pressed last, and how often in a row.
    clicked: Option<(Instant, (f64, f64), i64)>,
}

fn flags(mods: ModSet) -> CGEventFlags {
    let bits = [
        (ModSet::SHIFT, CGEventFlags::CGEventFlagShift),
        (ModSet::CTRL, CGEventFlags::CGEventFlagControl),
        (ModSet::ALT, CGEventFlags::CGEventFlagAlternate),
        (ModSet::SUPER, CGEventFlags::CGEventFlagCommand),
    ];
    let held = bits.into_iter().filter(|(of, _)| mods.contains(*of));
    held.map(|(_, flag)| flag).collect()
}

fn source() -> Result<CGEventSource> {
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState);
    source.map_err(|()| Error::other("macOS takes no input"))
}

fn made(event: std::result::Result<CGEvent, ()>) -> Result<CGEvent> {
    event.map_err(|()| Error::other("macOS does not take that"))
}

impl Hands {
    pub(super) const fn of(target: Target) -> Self {
        Self {
            target,
            place: None,
            at: (0.0, 0.0),
            held: ModSet::empty(),
            button: None,
            clicked: None,
        }
    }

    /// Whether what is done now lands there: on whatever lies on top, and what is
    /// typed in the window of the program that takes keys.
    fn is_ready(&self, there: Place, types: bool) -> Result<bool> {
        Ok(there.in_front
            && match (self.target, window(self.target)) {
                (Target::Window(..), Some(shown)) if types => tree::takes_keys(&shown.meant)?,
                _ => true,
            })
    }

    /// Where it is now, in front, and to `types` in. While a button is held it stays
    /// where it was.
    fn place(&mut self, types: bool) -> Result<Place> {
        if let Some(place) = self.place.filter(|_| self.button.is_some()) {
            return Ok(place);
        }
        self.place = None;
        let shown = || place(self.target)?.ok_or_else(|| Error::other("it shows nothing now"));
        let mut there = shown()?;
        let mut is_ready = self.is_ready(there, types)?;
        if let Some(pid) = self.target.pid().filter(|_| !is_ready) {
            if let (Target::Window(..), Some(shown)) = (self.target, window(self.target)) {
                tree::raise(&shown.meant)?;
            }
            desktop::to_front(pid)?;
            let ends = Instant::now() + GIVES_UP;
            while !is_ready && Instant::now() < ends {
                std::thread::sleep(COMES_WITHIN);
                there = shown()?;
                is_ready = self.is_ready(there, types)?;
            }
        }
        if !is_ready {
            return Err(Error::other("another window stays in front of it"));
        }
        self.place = Some(there);
        Ok(there)
    }

    pub(super) fn does(&mut self, what: Does) -> Result<()> {
        allowed::acts().map_err(Error::other)?;
        let place = self.place(matches!(what, Does::Acts(_)))?;
        match what {
            Does::Acts(acts) => {
                // Another program may draw a dialog, such as the one that saves, and
                // only what comes from the keyboard gets there.
                let own = self.target.pid().filter(|pid| !tree::is_asking(*pid));
                for act in acts {
                    self.acts(act, own)?;
                }
                Ok(())
            }
            Does::Points(x, y) => {
                self.at = (
                    x.mul_add(place.width, place.x),
                    y.mul_add(place.height, place.y),
                );
                let kind = match self.button {
                    None => CGEventType::MouseMoved,
                    Some(0) => CGEventType::LeftMouseDragged,
                    Some(1) => CGEventType::RightMouseDragged,
                    Some(_) => CGEventType::OtherMouseDragged,
                };
                self.mouse(kind, self.button.unwrap_or(0))
            }
            Does::Button(number, is_down) => self.presses(number, is_down),
            Does::Clicks(x, y) => {
                if !place.has((x, y)) {
                    return Err(Error::other("that is not in the window that is shown"));
                }
                self.at = (x, y);
                self.mouse(CGEventType::MouseMoved, 0)?;
                self.presses(0, true)?;
                self.presses(0, false)
            }
            Does::Turns(dx, dy) => {
                #[expect(clippy::cast_possible_truncation, reason = "nobody scrolls that far")]
                let by = |far: f64| -far.round() as i32;
                let pixels = ScrollEventUnit::PIXEL;
                let event = CGEvent::new_scroll_event(source()?, pixels, 2, by(dy), by(dx), 0);
                made(event)?.post(CGEventTapLocation::HID);
                Ok(())
            }
        }
    }

    fn acts(&mut self, act: Act, own: Option<i32>) -> Result<()> {
        let (code, is_down, held, text) = match act {
            Act::Holds(held) => {
                self.held = held;
                return Ok(());
            }
            Act::Key {
                code,
                is_down,
                held,
                text,
            } => (code, is_down, held, text),
        };
        let event = made(CGEvent::new_keyboard_event(source()?, code, is_down))?;
        event.set_flags(flags(held));
        if let Some(text) = text {
            event.set_string(&text);
        }
        // Straight to its program, so that nothing is typed into another one
        // that came to the front meanwhile.
        match own {
            Some(pid) => event.post_to_pid(pid),
            None => event.post(CGEventTapLocation::HID),
        }
        Ok(())
    }

    fn presses(&mut self, number: u32, is_down: bool) -> Result<()> {
        if !is_down && self.button != Some(number) {
            // It never went down, as something else was in front then.
            return Ok(());
        }
        if is_down {
            let again = self
                .clicked
                .filter(|(when, at, _)| when.elapsed() < TWICE_WITHIN && *at == self.at);
            let times = again.map_or(1, |(_, _, times)| times + 1);
            self.clicked = Some((Instant::now(), self.at, times));
        }
        self.button = is_down.then_some(number);
        let kind = match (number, is_down) {
            (0, true) => CGEventType::LeftMouseDown,
            (0, false) => CGEventType::LeftMouseUp,
            (1, true) => CGEventType::RightMouseDown,
            (1, false) => CGEventType::RightMouseUp,
            (_, true) => CGEventType::OtherMouseDown,
            (_, false) => CGEventType::OtherMouseUp,
        };
        self.mouse(kind, number)
    }

    fn mouse(&self, kind: CGEventType, number: u32) -> Result<()> {
        let button = match number {
            0 => CGMouseButton::Left,
            1 => CGMouseButton::Right,
            _ => CGMouseButton::Center,
        };
        let at = CGPoint::new(self.at.0, self.at.1);
        let event = made(CGEvent::new_mouse_event(source()?, kind, at, button))?;
        event.set_flags(flags(self.held));
        if number > 2 {
            event.set_integer_value_field(EventField::MOUSE_EVENT_BUTTON_NUMBER, number.into());
        }
        if !matches!(kind, CGEventType::MouseMoved) {
            let times = self.clicked.map_or(1, |(_, _, times)| times);
            event.set_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE, times);
        }
        event.post(CGEventTapLocation::HID);
        Ok(())
    }
}
