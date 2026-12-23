//! What a key or the pointer means here, before a block gets it.

use phux_client_core::blocks::{Area, Tiles};
use phux_config::KeybindingsCfg;
use phux_config::keybind::{ResolvedAction, Resolver};
use phux_core::block::BlockKey;
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};
use phux_protocol::input::mouse::{MouseAction, MouseButton, MouseEvent};

use super::acts::{By, Does, does};
use super::draw::place;
use crate::attach::action_registry::bound_chord_for;
use crate::attach::input_dispatch::chords::{ChordOutcome, consume_chord, enters_mode};
use crate::attach::render::TerminalRenderer;

/// The person's own keymap, and how far they are in it.
///
/// `copy-mode` starts reading back. Every key that is not bound is the
/// client's then, until `q`, escape or enter.
#[derive(Debug)]
pub(super) struct Keys {
    resolver: Resolver,
    /// The person reads back.
    pub(super) reads: bool,
    /// The keys that detach, if any do.
    pub(super) leave: Option<String>,
}

const LOCKS: ModSet = ModSet::CAPS_LOCK.union(ModSet::NUM_LOCK);

impl Keys {
    pub(super) fn new(resolver: Resolver, bound: &KeybindingsCfg) -> Self {
        let detach = crate::attach::resolved("detach", std::collections::BTreeMap::new());
        Self {
            resolver,
            reads: false,
            leave: bound_chord_for(Some(bound), &detach),
        }
    }

    /// Whether only the prefix was pressed yet.
    pub(super) fn is_pending(&self) -> bool {
        self.resolver.pending_at_prefix()
    }

    /// The key mode that is on, if one is.
    pub(super) fn mode(&self) -> Option<&str> {
        self.resolver.active_mode()
    }

    pub(super) fn key(&mut self, event: &KeyEvent) -> Does {
        match consume_chord(&mut self.resolver, event) {
            Some(ChordOutcome::Resolved(action)) => self.act(&action),
            Some(ChordOutcome::Partial | ChordOutcome::Swallowed) => Does::Nothing,
            None if !self.reads => Does::Type,
            None if event.action == KeyAction::Release => Does::Nothing,
            None => self.read(event),
        }
    }

    fn act(&mut self, action: &ResolvedAction) -> Does {
        match action.action.as_str() {
            "enter-mode" if enters_mode(&mut self.resolver, action) => Does::Nothing,
            "exit-mode" => {
                self.resolver.exit_mode();
                Does::Nothing
            }
            "copy-mode" => {
                self.reads = true;
                Does::Nothing
            }
            _ => {
                let does = does(action);
                // What is typed next is for the new one.
                self.reads &= !matches!(does, Does::Split(_) | Does::NewTab);
                does
            }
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
    /// Whether a block keeps it.
    pub(super) const fn is_held(&self) -> bool {
        self.held.is_some()
    }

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
    use phux_client::attach::input::StdinParser;
    use phux_config::keybind::Resolver;
    use phux_core::block::Side;
    use phux_protocol::input::InputEvent;

    use super::Keys;
    use crate::attach::driver::blocks::acts::{By, Called, Does, Place, To, What};

    type Failed = Box<dyn std::error::Error>;

    fn keys(config: &str) -> Result<Keys, Failed> {
        let config = phux_config::parse_with_defaults(config, "config.toml".as_ref())?;
        let mut bound = config.keybindings;
        let (resolver, wrong) = Resolver::new_effective(&mut bound);
        assert!(wrong.is_empty());
        Ok(Keys::new(resolver, &bound))
    }

    fn press(keys: &mut Keys, typed: &[u8]) -> Vec<Does> {
        let events = StdinParser::new().feed(typed).into_iter();
        let does = events.filter_map(|event| match event {
            InputEvent::Key(key) => Some(keys.key(&key)),
            _ => None,
        });
        does.collect()
    }

    fn does(typed: &[u8]) -> Result<Vec<Does>, Failed> {
        Ok(press(&mut keys("")?, typed))
    }

    #[test]
    fn only_what_is_bound_is_the_clients() -> Result<(), Failed> {
        assert_eq!(does(b"d")?, [Does::Type]);
        assert_eq!(does(b"\x01d")?, [Does::Nothing, Does::Detach]);
        let next = Does::Look(To::Tab(1));
        assert_eq!(does(b"\x01nd")?, [Does::Nothing, next, Does::Type]);
        let left = Does::Look(To::Side(Side::Left));
        assert_eq!(does(b"\x01h")?[1], left);
        assert_eq!(does(b"\x013")?[1], Does::Look(To::TabAt(3)));
        assert_eq!(does(b"\x01%")?[1], Does::Split(Side::Right));
        assert_eq!(does(b"\x01\"")?[1], Does::Split(Side::Below));
        assert_eq!(does(b"\x01c")?[1], Does::NewTab);
        assert_eq!(does(b"\x01H")?[1], Does::Resize(Side::Left, 5));
        assert_eq!(does(b"\x01<")?[1], Does::MoveTab(Place::Further(-1)));
        assert_eq!(does(b"\x01x")?[1], Does::Close(What::Pane));
        assert_eq!(does(b"\x01X")?[1], Does::Close(What::Tab));
        assert_eq!(does(b"\x01,")?[1], Does::Rename(Called::Tab, None));
        assert_eq!(does(b"\x01$")?[1], Does::Rename(Called::Session, None));
        // As in 1.x, one that is not bound is typed.
        assert_eq!(does(b"\x01\x01d")?, [Does::Nothing, Does::Type, Does::Type]);
        assert_eq!(does(b"\x01S")?[1], Does::NotYet("settings".to_owned()));
        Ok(())
    }

    #[test]
    fn the_keys_are_the_persons_own() -> Result<(), Failed> {
        let config = "[keybindings]\nprefix = 'C-b'\n\
            [keybindings.prefix-table]\n'd' = 'new-tab'\n'Q' = 'detach'\n\
            [keybindings.global]\n'M-v' = { action = 'split-pane', direction = 'vertical' }\n";
        let mut keys = keys(config)?;
        assert_eq!(keys.leave.as_deref(), Some("C-b Q"));
        assert_eq!(press(&mut keys, b"\x01"), [Does::Type]);
        assert_eq!(press(&mut keys, b"\x02d"), [Does::Nothing, Does::NewTab]);
        assert_eq!(press(&mut keys, b"\x1bv"), [Does::Split(Side::Right)]);
        Ok(())
    }

    #[test]
    fn a_key_mode_is_on_until_it_is_left() -> Result<(), Failed> {
        let mut keys = keys("")?;
        press(&mut keys, b"\x01R");
        assert_eq!(keys.mode(), Some("resize"));
        assert_eq!(press(&mut keys, b"q"), [Does::Nothing]);
        press(&mut keys, b"\r");
        assert_eq!(keys.mode(), None);
        assert_eq!(press(&mut keys, b"q"), [Does::Type]);
        Ok(())
    }

    #[test]
    fn a_person_who_reads_back_types_nothing() -> Result<(), Failed> {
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
        assert_eq!(does(b"\x01[kxqk")?, read);
        assert_eq!(does(b"\x01[\x1b[5~")?[2], page);
        let ends = [
            Does::Nothing,
            Does::Nothing,
            Does::Scroll(By::Top),
            Does::Return,
        ];
        assert_eq!(does(b"\x01[gG")?, ends);
        // The client's other keys still are, and a new block is typed into.
        assert_eq!(does(b"\x01[\x01d")?[3], Does::Detach);
        let split = does(b"\x01[\x01%k")?;
        assert_eq!(split[3..], [Does::Split(Side::Right), Does::Type]);
        Ok(())
    }
}
