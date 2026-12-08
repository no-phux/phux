//! Moving the pick through a list from its search field: the palette, the
//! path picker and the inbox share these keys.

use rune::{Key, KeyEvent};

/// How far Page Up and Page Down move the pick: about one screen of rows.
pub(in crate::desk) const PAGE: usize = 8;

/// One move the keys can ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Next,
    Previous,
    PageDown,
    PageUp,
    First,
    Last,
}

/// The letter of a bare Control chord, however the platform spelt it: a
/// letter with Control held, or the control character it types.
fn control_letter(event: &KeyEvent) -> Option<char> {
    let mods = event.mods;
    if !mods.ctrl || mods.shift || mods.alt || mods.logo {
        return None;
    }
    let c = match &event.key {
        Key::Text(text) => text.chars().next()?,
        Key::Command(c) => *c,
        _ => return None,
    };
    let letter = match c {
        '\u{1}'..='\u{1a}' => char::from(c as u8 + b'`'),
        c => c.to_ascii_lowercase(),
    };
    Some(letter)
}

/// The move an emacs or vim chord asks for: ⌃N and ⌃J down, ⌃P and ⌃K up,
/// as fzf, Raycast and Xcode's Open Quickly take them. Only on macOS, where
/// Control is not the command key, so ⌃N never shadows a New chord.
fn chord_step(event: &KeyEvent) -> Option<Step> {
    if !cfg!(any(target_os = "macos", target_os = "ios")) {
        return None;
    }
    match control_letter(event)? {
        'n' | 'j' => Some(Step::Next),
        'p' | 'k' => Some(Step::Previous),
        _ => None,
    }
}

/// The move a key asks for. Home and End belong to the field's caret while
/// it holds text (`typed`); on an empty field they go to the ends of the
/// list.
fn step(event: &KeyEvent, typed: bool) -> Option<Step> {
    let plain = !(event.mods.cmd || event.mods.ctrl || event.mods.alt);
    // ⇧Tab goes back, as it does through any list.
    let shift_tab = event.key == Key::Tab && event.mods.shift;
    match event.key {
        Key::Down | Key::Tab if plain && !shift_tab => Some(Step::Next),
        Key::Up | Key::Tab if plain => Some(Step::Previous),
        Key::PageDown if plain => Some(Step::PageDown),
        Key::PageUp if plain => Some(Step::PageUp),
        Key::Home if plain && !typed => Some(Step::First),
        Key::End if plain && !typed => Some(Step::Last),
        _ => chord_step(event),
    }
}

/// Where a key moves the pick in a list of `count` from `at`. Down, Tab,
/// ⌃N and ⌃J go to the next row and Up, ⇧Tab, ⌃P and ⌃K to the one before,
/// round from either end; Page Down and Page Up move a page and stop at the
/// ends; Home and End jump there while the field is empty (`typed` false).
/// Any other key, or an empty list, moves nothing.
pub(in crate::desk) fn list_nav(
    count: usize,
    at: usize,
    event: &KeyEvent,
    typed: bool,
) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let last = count - 1;
    let at = at.min(last);
    Some(match step(event, typed)? {
        Step::Next => (at + 1) % count,
        Step::Previous => (at + count - 1) % count,
        Step::PageDown => (at + PAGE).min(last),
        Step::PageUp => at.saturating_sub(PAGE),
        Step::First => 0,
        Step::Last => last,
    })
}

#[cfg(test)]
mod tests {
    use rune::{Key, KeyEvent, Mods};

    use super::{PAGE, list_nav};

    fn with(key: Key, mods: Mods) -> KeyEvent {
        KeyEvent { key, mods }
    }

    fn bare(key: Key) -> KeyEvent {
        with(key, Mods::default())
    }

    fn ctrl(c: &str) -> KeyEvent {
        let mods = Mods {
            ctrl: true,
            ..Mods::default()
        };
        with(Key::Text(c.to_owned()), mods)
    }

    fn shift_tab() -> KeyEvent {
        let mods = Mods {
            shift: true,
            ..Mods::default()
        };
        with(Key::Tab, mods)
    }

    #[test]
    fn list_nav_accepts_emacs_and_vim_chords() {
        let mac = cfg!(any(target_os = "macos", target_os = "ios"));
        let cases = [
            (bare(Key::Down), Some(3)),
            (bare(Key::Tab), Some(3)),
            (bare(Key::Up), Some(1)),
            (shift_tab(), Some(1)),
            (ctrl("n"), mac.then_some(3)),
            (ctrl("j"), mac.then_some(3)),
            (ctrl("p"), mac.then_some(1)),
            (ctrl("k"), mac.then_some(1)),
            // The control character a native ⌃N types.
            (ctrl("\u{e}"), mac.then_some(3)),
            (ctrl("a"), None),
            (bare(Key::Text("n".into())), None),
        ];
        for (event, want) in cases {
            assert_eq!(list_nav(20, 2, &event, false), want, "{event:?}");
        }
    }

    #[test]
    fn pages_stop_at_the_ends_and_rows_wrap() {
        assert_eq!(list_nav(20, 2, &bare(Key::PageDown), false), Some(2 + PAGE));
        assert_eq!(list_nav(20, 17, &bare(Key::PageDown), false), Some(19));
        assert_eq!(list_nav(20, 3, &bare(Key::PageUp), false), Some(0));
        assert_eq!(list_nav(5, 4, &bare(Key::Down), false), Some(0));
        assert_eq!(list_nav(5, 0, &bare(Key::Up), false), Some(4));
        assert_eq!(list_nav(0, 0, &bare(Key::Down), false), None);
    }

    #[test]
    fn home_and_end_stay_with_a_typed_query() {
        assert_eq!(list_nav(9, 4, &bare(Key::Home), false), Some(0));
        assert_eq!(list_nav(9, 4, &bare(Key::End), false), Some(8));
        assert_eq!(list_nav(9, 4, &bare(Key::Home), true), None);
        assert_eq!(list_nav(9, 4, &bare(Key::End), true), None);
    }

    #[test]
    fn command_arrows_are_the_fields() {
        let cmd = Mods {
            cmd: true,
            ..Mods::default()
        };
        assert_eq!(list_nav(9, 4, &with(Key::Down, cmd), false), None);
    }
}
