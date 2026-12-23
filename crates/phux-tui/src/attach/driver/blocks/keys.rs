//! What a key or the pointer means here, before a block gets it.

use phux_client_core::blocks::{Area, Tiles};
use phux_core::block::{BlockKey, Side};
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};
use phux_protocol::input::mouse::{MouseAction, MouseButton, MouseEvent};

use super::draw::place;
use crate::attach::render::TerminalRenderer;

/// What to do with a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Does {
    /// It is for the block with the keyboard.
    Type,
    /// Nothing.
    Nothing,
    Detach,
    /// Show the tab so many further, round the end.
    Tab(isize),
    Look(Side),
    /// Move through what a block showed before.
    Scroll(By),
    /// Back to what it shows now.
    Return,
}

/// How far to move, up when it is less than 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum By {
    Lines(isize),
    /// Halves of the block's height.
    Halves(isize),
    Top,
}

/// The keys that are the client's own: `C-a`, then one more. They are those
/// of the 1.x defaults; reading the person's own comes later.
///
/// `C-a [` starts reading back, and so does `C-a` with page up. Every key is
/// the client's then, until `q`, escape or enter.
#[derive(Debug, Default)]
pub(super) struct Keys {
    /// The first one was pressed.
    armed: bool,
    /// The person reads back.
    pub(super) reads: bool,
}

const LOCKS: ModSet = ModSet::CAPS_LOCK.union(ModSet::NUM_LOCK);

impl Keys {
    pub(super) fn key(&mut self, event: &KeyEvent) -> Does {
        if event.action == KeyAction::Release {
            let ours = self.armed || self.reads;
            return if ours { Does::Nothing } else { Does::Type };
        }
        let is_prefix = event.key == PhysicalKey::A && event.mods.difference(LOCKS) == ModSet::CTRL;
        if !self.armed {
            self.armed = is_prefix;
            return match (is_prefix, self.reads) {
                (true, _) => Does::Nothing,
                (false, true) => self.read(event),
                (false, false) => Does::Type,
            };
        }
        self.armed = false;
        match event.key {
            PhysicalKey::A if is_prefix && !self.reads => Does::Type,
            PhysicalKey::BracketLeft => {
                self.reads = true;
                Does::Nothing
            }
            PhysicalKey::PageUp => {
                self.reads = true;
                Does::Scroll(By::Halves(-2))
            }
            PhysicalKey::D => Does::Detach,
            PhysicalKey::N => Does::Tab(1),
            PhysicalKey::P => Does::Tab(-1),
            PhysicalKey::ArrowLeft => Does::Look(Side::Left),
            PhysicalKey::ArrowRight => Does::Look(Side::Right),
            PhysicalKey::ArrowUp => Does::Look(Side::Above),
            PhysicalKey::ArrowDown => Does::Look(Side::Below),
            _ => Does::Nothing,
        }
    }

    /// A key while the person reads back.
    fn read(&mut self, event: &KeyEvent) -> Does {
        let mods = event.mods.difference(LOCKS);
        let (ctrl, shift) = (mods == ModSet::CTRL, mods.contains(ModSet::SHIFT));
        let by = match event.key {
            PhysicalKey::C if ctrl => return self.stop(),
            PhysicalKey::B if ctrl => By::Halves(-2),
            PhysicalKey::F if ctrl => By::Halves(2),
            PhysicalKey::U if ctrl => By::Halves(-1),
            PhysicalKey::D if ctrl => By::Halves(1),
            _ if ctrl => return Does::Nothing,
            PhysicalKey::Q | PhysicalKey::Escape | PhysicalKey::Enter | PhysicalKey::End => {
                return self.stop();
            }
            PhysicalKey::G if shift || event.text.as_deref() == Some("G") => return self.stop(),
            PhysicalKey::ArrowUp | PhysicalKey::K => By::Lines(-1),
            PhysicalKey::ArrowDown | PhysicalKey::J => By::Lines(1),
            PhysicalKey::PageUp => By::Halves(-2),
            PhysicalKey::PageDown | PhysicalKey::Space => By::Halves(2),
            PhysicalKey::Home | PhysicalKey::G => By::Top,
            _ => return Does::Nothing,
        };
        Does::Scroll(by)
    }

    const fn stop(&mut self) -> Does {
        self.reads = false;
        Does::Return
    }
}

/// How many lines a turn of the wheel moves, if it is one.
pub(super) const fn wheel(event: &MouseEvent) -> Option<isize> {
    match (event.action, event.button) {
        (MouseAction::Press, MouseButton::Four) => Some(-3),
        (MouseAction::Press, MouseButton::Five) => Some(3),
        _ => None,
    }
}

/// The pointer. A block that was pressed in keeps it until it is let go.
#[derive(Debug, Default)]
pub(super) struct Pointer {
    held: Option<BlockKey>,
}

impl Pointer {
    /// Whose it is, and the event in that block's own pixels. `event` is in
    /// cells of the host. `extent` says how large what a block shows is, and
    /// `cell` how large a cell.
    pub(super) fn event(
        &mut self,
        mut event: MouseEvent,
        tiles: &Tiles,
        extent: impl Fn(BlockKey) -> Option<(u16, u16)>,
        cell: (u16, u16),
    ) -> Option<(BlockKey, InputEvent)> {
        let under = || {
            let mut spots = tiles.spots.iter();
            spots.find(|tile| holds(tile.area, event.x, event.y))
        };
        let held = self.held.and_then(|held| {
            let mut spots = tiles.spots.iter();
            spots.find(|tile| tile.spot.drawn == held)
        });
        let tile = held.or_else(under);
        match event.action {
            // A wheel is pressed and never let go.
            MouseAction::Press if !is_button(&event) => {}
            MouseAction::Press => self.held = tile.map(|tile| tile.spot.drawn),
            MouseAction::Release => self.held = None,
            MouseAction::Motion => {}
        }
        let tile = tile?;
        let block = tile.spot.drawn;
        let (at, size) = place(tile.area);
        let (origin, clip) = TerminalRenderer::inner(at, size, extent(block)?);
        let within = |n: f64, from: u16, room: u16, cell: u16| {
            let last = f64::from(room.saturating_sub(1));
            (n - f64::from(from)).clamp(0.0, last) * f64::from(cell)
        };
        event.x = within(event.x, origin.0, clip.0, cell.0);
        event.y = within(event.y, origin.1, clip.1, cell.1);
        Some((block, InputEvent::Mouse(event)))
    }
}

/// Whether it is a button, which is let go again, and no wheel.
pub(super) const fn is_button(event: &MouseEvent) -> bool {
    matches!(
        event.button,
        MouseButton::Left | MouseButton::Middle | MouseButton::Right
    )
}

fn holds(area: Area, x: f64, y: f64) -> bool {
    let within = |n: f64, from: u32, room: u32| {
        n >= f64::from(from) && n < f64::from(from.saturating_add(room))
    };
    within(x, area.x, area.width) && within(y, area.y, area.height)
}

#[cfg(test)]
mod tests {
    use super::{By, Does, Keys};
    use phux_client::attach::input::StdinParser;
    use phux_core::block::Side;
    use phux_protocol::input::InputEvent;

    fn does(typed: &[u8]) -> Vec<Does> {
        let mut keys = Keys::default();
        let events = StdinParser::new().feed(typed).into_iter();
        let keys = events.filter_map(|event| match event {
            InputEvent::Key(key) => Some(keys.key(&key)),
            _ => None,
        });
        keys.collect()
    }

    #[test]
    fn only_what_follows_the_prefix_is_the_clients() {
        assert_eq!(does(b"d"), [Does::Type]);
        assert_eq!(does(b"\x01d"), [Does::Nothing, Does::Detach]);
        assert_eq!(does(b"\x01nd"), [Does::Nothing, Does::Tab(1), Does::Type]);
        let left = [Does::Nothing, Does::Look(Side::Left)];
        assert_eq!(does(b"\x01\x1b[D"), left);
        // An unknown one is not typed by accident.
        assert_eq!(does(b"\x01zz"), [Does::Nothing, Does::Nothing, Does::Type]);
        assert_eq!(does(b"\x01\x01d"), [Does::Nothing, Does::Type, Does::Type]);
    }

    #[test]
    fn a_person_who_reads_back_types_nothing() {
        let up = Does::Scroll(By::Lines(-1));
        let page = Does::Scroll(By::Halves(-2));
        let read = [
            Does::Nothing,
            Does::Nothing,
            up,
            Does::Nothing,
            Does::Return,
            Does::Type,
        ];
        assert_eq!(does(b"\x01[kxqk"), read);
        assert_eq!(does(b"\x01\x1b[5~\x1b[5~"), [Does::Nothing, page, page]);
        let ends = [
            Does::Nothing,
            Does::Nothing,
            Does::Scroll(By::Top),
            Does::Return,
        ];
        assert_eq!(does(b"\x01[gG"), ends);
        // The client's other keys still are.
        assert_eq!(does(b"\x01[\x01d")[3], Does::Detach);
    }
}
