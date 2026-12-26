//! Keys and the pointer, in the browser's words.

use std::time::{Duration, Instant};

use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};
use phux_protocol::input::mouse::{MouseAction, MouseButton, MouseEvent};
use serde_json::{Value, json};

/// What to ask, in order.
pub(crate) type Asks = Vec<(&'static str, Value)>;

const KEY: &str = "Input.dispatchKeyEvent";
const MOUSE: &str = "Input.dispatchMouseEvent";
/// How far a page goes with one notch of a wheel, in points.
const NOTCH: f64 = 100.0;
/// Presses closer together than this count up: two are a double click.
const AGAIN_WITHIN: Duration = Duration::from_millis(500);
const AGAIN_NEAR: f64 = 4.0;

/// The modifiers, as the browser counts them.
fn modifiers(mods: ModSet) -> u32 {
    let bits = [
        (ModSet::ALT, 1),
        (ModSet::CTRL, 2),
        (ModSet::SUPER, 4),
        (ModSet::SHIFT, 8),
    ];
    let held = bits.iter().filter(|(of, _)| mods.contains(*of));
    held.map(|(_, bit)| bit).sum()
}

/// What a key means to a text, held with the key that this computer uses for
/// such things.
const fn command(key: PhysicalKey, shift: bool) -> Option<&'static str> {
    Some(match key {
        PhysicalKey::A => "selectAll",
        PhysicalKey::C => "copy",
        PhysicalKey::X => "cut",
        PhysicalKey::Z if shift => "redo",
        PhysicalKey::Z => "undo",
        PhysicalKey::Y => "redo",
        _ => return None,
    })
}

/// A person at another kind of computer holds Ctrl for Command, or Command
/// for Ctrl. Both mean the one that the browser's computer uses.
fn as_here(event: &KeyEvent, on_mac: bool) -> (ModSet, Option<&'static str>) {
    let mods = event.mods;
    let command = command(event.key, mods.contains(ModSet::SHIFT));
    let either = ModSet::CTRL.union(ModSet::SUPER);
    let held = mods.intersection(either);
    let is_one = !held.is_empty() && held != either;
    if !is_one || command.is_none() {
        return (mods, None);
    }
    let here = if on_mac { ModSet::SUPER } else { ModSet::CTRL };
    // On a Mac the menu bar does it, and there is none.
    (
        mods.difference(either).union(here),
        command.filter(|_| on_mac),
    )
}

/// A key that went down, stayed there or came up.
pub(crate) fn key(event: &KeyEvent) -> Asks {
    let (mods, command) = as_here(event, cfg!(target_os = "macos"));
    let name = key_name(event);
    let mut said = json!({
        "type": "keyUp",
        "modifiers": modifiers(mods),
        "code": code(event.key),
        "key": name,
        "windowsVirtualKeyCode": number(event.key),
    });
    if event.action != KeyAction::Release {
        let holds = mods
            .difference(event.consumed_mods)
            .intersects(ModSet::CTRL.union(ModSet::ALT).union(ModSet::SUPER));
        let text = match event.key {
            PhysicalKey::Enter | PhysicalKey::NumpadEnter => Some("\r"),
            _ => event.text.as_deref(),
        };
        let text = text.filter(|_| !holds);
        // One without text is no less a key.
        said["type"] = json!(if text.is_some() {
            "keyDown"
        } else {
            "rawKeyDown"
        });
        if let Some(text) = text {
            said["text"] = json!(text);
        }
        said["autoRepeat"] = json!(event.action == KeyAction::Repeat);
        if let Some(command) = command {
            said["commands"] = json!([command]);
        }
    }
    vec![(KEY, said)]
}

/// The key a script named, such as `Enter`, `a` or `Control+Shift+Tab`, down
/// and up.
pub(crate) fn named(name: &str) -> Result<Asks, String> {
    let unknown = || format!("there is no key {name:?}");
    // A plus is a key too.
    let split = name.char_indices().rev().skip(1).find(|(_, c)| *c == '+');
    let (held, last) = split.map_or(("", name), |(at, _)| (&name[..at], &name[at + 1..]));
    let mut mods = ModSet::empty();
    for held in held.split('+').filter(|held| !held.is_empty()) {
        mods |= match held.to_ascii_lowercase().as_str() {
            "shift" => ModSet::SHIFT,
            "control" | "ctrl" => ModSet::CTRL,
            "alt" | "option" => ModSet::ALT,
            "meta" | "super" | "cmd" | "command" => ModSet::SUPER,
            _ => return Err(unknown()),
        };
    }
    let mut chars = last.chars();
    let only = chars.next().filter(|_| chars.as_str().is_empty());
    let key = only.map_or_else(
        || every_key().find(|key| code(*key).eq_ignore_ascii_case(last)),
        |only| every_key().find(|key| typed(*key) == Some(only.to_ascii_lowercase())),
    );
    let key = match (key, only) {
        (Some(key), _) => key,
        (None, Some(_)) => PhysicalKey::Unidentified,
        (None, None) => return Err(unknown()),
    };
    let event = |action| KeyEvent {
        action,
        key,
        mods,
        consumed_mods: ModSet::empty(),
        composing: false,
        text: only.map(String::from),
        unshifted_codepoint: None,
    };
    Ok([event(KeyAction::Press), event(KeyAction::Release)]
        .iter()
        .flat_map(self::key)
        .collect())
}

/// Every key there is a number for.
fn every_key() -> impl Iterator<Item = PhysicalKey> {
    (1..=u32::from(u8::MAX)).filter_map(|number| PhysicalKey::try_from(number).ok())
}

/// What a page calls the key.
fn key_name(event: &KeyEvent) -> String {
    if matches!(event.key, PhysicalKey::NumpadEnter) {
        return "Enter".to_owned();
    }
    if let Some(text) = event.text.as_ref().filter(|text| !text.is_empty()) {
        return text.clone();
    }
    if let Some(plain) = event.unshifted_codepoint.and_then(char::from_u32) {
        return plain.to_string();
    }
    if let Some(plain) = typed(event.key) {
        return plain.to_string();
    }
    let code = code(event.key);
    // Of two alike a page is told which only by the code.
    let either = ["Shift", "Control", "Alt", "Meta"];
    let one = either.into_iter().find(|name| code.starts_with(name));
    one.map_or(code, str::to_owned)
}

/// The key by its place on the keyboard, as W3C names it.
fn code(key: PhysicalKey) -> String {
    let name = format!("{key:?}");
    if name.len() == 1 {
        format!("Key{name}")
    } else {
        name
    }
}

/// What a key types on an American keyboard, without Shift.
fn typed(key: PhysicalKey) -> Option<char> {
    let name = format!("{key:?}");
    let digit = name
        .strip_prefix("Digit")
        .or_else(|| name.strip_prefix("Numpad"));
    if let Some(digit) = digit.filter(|digit| digit.len() == 1) {
        return digit.chars().next();
    }
    if name.len() == 1 {
        return name.to_ascii_lowercase().chars().next();
    }
    Some(match key {
        PhysicalKey::Space => ' ',
        PhysicalKey::Backquote => '`',
        PhysicalKey::Backslash => '\\',
        PhysicalKey::BracketLeft => '[',
        PhysicalKey::BracketRight => ']',
        PhysicalKey::Comma => ',',
        PhysicalKey::Equal => '=',
        PhysicalKey::Minus => '-',
        PhysicalKey::Period => '.',
        PhysicalKey::Quote => '\'',
        PhysicalKey::Semicolon => ';',
        PhysicalKey::Slash => '/',
        _ => return None,
    })
}

/// The old number that a page may still ask for. The browser's own editing
/// goes by it too.
fn number(key: PhysicalKey) -> u32 {
    use PhysicalKey as K;
    let plain = typed(key).filter(char::is_ascii_alphanumeric);
    if let Some(plain) = plain {
        return u32::from(plain.to_ascii_uppercase());
    }
    let function = format!("{key:?}");
    let function = function
        .strip_prefix('F')
        .and_then(|n| n.parse::<u32>().ok());
    if let Some(n) = function {
        return 111 + n;
    }
    match key {
        K::Backspace => 8,
        K::Tab => 9,
        K::Enter | K::NumpadEnter => 13,
        K::ShiftLeft | K::ShiftRight => 16,
        K::ControlLeft | K::ControlRight => 17,
        K::AltLeft | K::AltRight => 18,
        K::CapsLock => 20,
        K::Escape => 27,
        K::Space => 32,
        K::PageUp | K::NumpadPageUp => 33,
        K::PageDown | K::NumpadPageDown => 34,
        K::End | K::NumpadEnd => 35,
        K::Home | K::NumpadHome => 36,
        K::ArrowLeft | K::NumpadLeft => 37,
        K::ArrowUp | K::NumpadUp => 38,
        K::ArrowRight | K::NumpadRight => 39,
        K::ArrowDown | K::NumpadDown => 40,
        K::Insert | K::NumpadInsert => 45,
        K::Delete | K::NumpadDelete => 46,
        K::MetaLeft => 91,
        K::MetaRight => 92,
        K::ContextMenu => 93,
        K::Semicolon => 186,
        K::Equal => 187,
        K::Comma => 188,
        K::Minus => 189,
        K::Period => 190,
        K::Slash => 191,
        K::Backquote => 192,
        K::BracketLeft => 219,
        K::Backslash => 220,
        K::BracketRight => 221,
        K::Quote => 222,
        _ => 0,
    }
}

/// The pointer over a page, and how often it was pressed in one place.
#[derive(Debug, Default)]
pub(crate) struct Pointer {
    held: u32,
    last: Option<(MouseButton, f64, f64, Instant)>,
    times: u32,
}

/// Its names and its bits for the buttons that a page knows.
const fn button(button: MouseButton) -> (&'static str, u32) {
    match button {
        MouseButton::Left => ("left", 1),
        MouseButton::Right => ("right", 2),
        MouseButton::Middle => ("middle", 4),
        MouseButton::Eight => ("back", 8),
        MouseButton::Nine => ("forward", 16),
        _ => ("none", 0),
    }
}

impl Pointer {
    /// What the pointer did at a point of the picture that is `dense` pixels
    /// for each of the page's.
    pub(crate) fn did(&mut self, event: &MouseEvent, dense: f64, now: Instant) -> Asks {
        let (x, y) = (event.x / dense, event.y / dense);
        // A terminal's wheel is four buttons.
        let turned = match event.button {
            MouseButton::Four => Some((0.0, -NOTCH)),
            MouseButton::Five => Some((0.0, NOTCH)),
            MouseButton::Six => Some((-NOTCH, 0.0)),
            MouseButton::Seven => Some((NOTCH, 0.0)),
            _ => None,
        };
        let mods = modifiers(event.mods);
        if let Some(by) = turned {
            let is_turn = event.action == MouseAction::Press;
            let asks = is_turn.then(|| wheel((x, y), by, mods));
            return asks.into_iter().collect();
        }
        let (name, bit) = button(event.button);
        let kind = match event.action {
            MouseAction::Motion => "mouseMoved",
            MouseAction::Press => {
                self.pressed(event.button, (x, y), now);
                self.held |= bit;
                "mousePressed"
            }
            MouseAction::Release => {
                self.held &= !bit;
                "mouseReleased"
            }
        };
        let times = if kind == "mouseMoved" { 0 } else { self.times };
        let said = json!({
            "type": kind, "x": x, "y": y, "button": name, "buttons": self.held,
            "modifiers": mods, "clickCount": times,
        });
        vec![(MOUSE, said)]
    }

    fn pressed(&mut self, button: MouseButton, (x, y): (f64, f64), now: Instant) {
        let again = self.last.is_some_and(|(last, at_x, at_y, at)| {
            last == button
                && now.duration_since(at) < AGAIN_WITHIN
                && (x - at_x).abs() < AGAIN_NEAR
                && (y - at_y).abs() < AGAIN_NEAR
        });
        self.times = if again { self.times + 1 } else { 1 };
        self.last = Some((button, x, y, now));
    }
}

/// Go on by so many points, with the pointer there.
pub(crate) fn wheel(
    (x, y): (f64, f64),
    (dx, dy): (f64, f64),
    modifiers: u32,
) -> (&'static str, Value) {
    let said = json!({
        "type": "mouseWheel", "x": x, "y": y, "deltaX": dx, "deltaY": dy,
        "modifiers": modifiers,
    });
    (MOUSE, said)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: PhysicalKey, mods: ModSet, text: Option<&str>) -> KeyEvent {
        KeyEvent {
            action: KeyAction::Press,
            key,
            mods,
            consumed_mods: ModSet::empty(),
            composing: false,
            text: text.map(str::to_owned),
            unshifted_codepoint: None,
        }
    }

    fn said(event: &KeyEvent) -> Value {
        key(event).remove(0).1
    }

    #[test]
    fn a_letter_types_itself_and_a_held_key_does_not() {
        let a = said(&press(PhysicalKey::A, ModSet::SHIFT, Some("A")));
        assert_eq!(
            (&a["type"], &a["text"], &a["key"]),
            (&json!("keyDown"), &json!("A"), &json!("A"))
        );
        assert_eq!(
            (&a["code"], &a["windowsVirtualKeyCode"]),
            (&json!("KeyA"), &json!(65))
        );
        let held = said(&press(PhysicalKey::K, ModSet::CTRL, Some("k")));
        assert_eq!(
            (&held["type"], &held["text"]),
            (&json!("rawKeyDown"), &Value::Null)
        );
        // Only this one also sends a form.
        assert_eq!(
            said(&press(PhysicalKey::Enter, ModSet::empty(), None))["text"],
            "\r"
        );
        let left = said(&press(PhysicalKey::ArrowLeft, ModSet::empty(), None));
        assert_eq!(
            (&left["key"], &left["windowsVirtualKeyCode"]),
            (&json!("ArrowLeft"), &json!(37))
        );
        // What a key of two layers makes is text.
        let mut at = press(PhysicalKey::L, ModSet::ALT, Some("@"));
        at.consumed_mods = ModSet::ALT;
        assert_eq!(said(&at)["text"], "@");
    }

    #[test]
    fn command_and_ctrl_mean_what_the_browser_s_computer_uses() {
        for held in [ModSet::CTRL, ModSet::SUPER] {
            let all = press(PhysicalKey::A, held, None);
            assert_eq!(as_here(&all, false), (ModSet::CTRL, None));
            assert_eq!(as_here(&all, true), (ModSet::SUPER, Some("selectAll")));
            // A page may use the others itself.
            assert_eq!(
                as_here(&press(PhysicalKey::K, held, None), true),
                (held, None)
            );
        }
    }

    #[test]
    fn a_script_names_keys() -> Result<(), String> {
        let tab = named("Control+Shift+Tab")?;
        assert_eq!(
            (&tab[0].1["code"], &tab[0].1["modifiers"]),
            (&json!("Tab"), &json!(10))
        );
        assert_eq!(tab[1].1["type"], "keyUp");
        assert_eq!(named("arrowdown")?[0].1["key"], "ArrowDown");
        assert_eq!(named("a")?[0].1["text"], "a");
        assert_eq!(named("Control++")?[0].1["key"], "+");
        assert_eq!(named("é")?[0].1["text"], "é");
        assert!(named("Hyper+a").is_err() && named("Nothing").is_err());
        Ok(())
    }

    #[test]
    fn a_click_lands_where_the_picture_was_clicked() {
        let mut pointer = Pointer::default();
        let now = Instant::now();
        let mut does = |action, button, x| {
            let event = MouseEvent {
                action,
                button,
                mods: ModSet::empty(),
                x,
                y: 40.0,
            };
            pointer.did(&event, 2.0, now)
        };
        let down = does(MouseAction::Press, MouseButton::Left, 100.0)
            .remove(0)
            .1;
        assert_eq!(
            (&down["x"], &down["y"], &down["clickCount"]),
            (&json!(50.0), &json!(20.0), &json!(1))
        );
        let moved = does(MouseAction::Motion, MouseButton::Left, 200.0)
            .remove(0)
            .1;
        assert_eq!(
            (&moved["buttons"], &moved["clickCount"]),
            (&json!(1), &json!(0))
        );
        assert_eq!(
            does(MouseAction::Release, MouseButton::Left, 200.0)[0].1["buttons"],
            0
        );
        does(MouseAction::Press, MouseButton::Left, 200.0);
        assert_eq!(
            does(MouseAction::Press, MouseButton::Left, 201.0)[0].1["clickCount"],
            2
        );
        let turned = does(MouseAction::Press, MouseButton::Five, 200.0);
        assert_eq!(turned[0].1["deltaY"], 100.0);
        assert!(does(MouseAction::Release, MouseButton::Five, 200.0).is_empty());
    }
}
