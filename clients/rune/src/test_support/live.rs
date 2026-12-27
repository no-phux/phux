//! The window as a person has it. [`live`] builds the app's own runtime
//! (its fonts and keys), so Rune lands what no input caused, a
//! server's news, in one frame unless the commit asks for motion, as the
//! real window does. [`press`] presses a command's own chord, so what it
//! changes moves as a key press's change does. A motion test drives these,
//! never [`super::app`], which animates every change whoever caused it.

use rune::{Env, Key, KeyEvent, Mods, Runtime};

use crate::desk::Desk;
use crate::keys::Cap;
use crate::keys::Shortcut;

/// `desk` in the app's window, `size` points, under `env`, its first
/// frame built.
pub(crate) fn live(desk: Desk, size: (f32, f32), env: Env) -> Runtime<Desk> {
    // Never the app's own `setup` and `poll`: they reach out to this
    // machine (its server, its machines, its plugins), and a test sees
    // only its fixture. The poll keeps the app's clock, which the windows
    // a motion keeps (a sidebar moving, a connection settling) read, and
    // takes down a toast whose time is up as `poll` does, moving as it
    // asks, and feeds a wheel's travel through history.
    let spec = rune::AppSpec {
        setup: None,
        poll: Some(|desk: &mut Desk, clock, tx| {
            desk.set_clock(clock);
            // The which-key panel's delay is the window's own timer too.
            let gone = desk.expire_notice(tx);
            desk.animate_arrivals(gone, false, tx);
            // A wheel's travel through history is the window's own motion,
            // as is a paged switcher card settling in from the side.
            gone | desk.tick_wheel(tx) | desk.settle_switcher(tx)
        }),
        ..crate::app_spec(size, size)
    };
    let mut rt = rune::App::new(spec)
        .tab_visits_controls(crate::TAB_VISITS_CONTROLS)
        .init(move || desk)
        .headless_runtime(size, env);
    rt.frame(0.0);
    rt
}

/// The key press `action`'s first chord makes on this platform.
pub(crate) fn chord(action: Shortcut) -> KeyEvent {
    let command =
        crate::keys::command(action).unwrap_or_else(|| panic!("{action:?} has no command"));
    let chord = *command
        .chords()
        .first()
        .unwrap_or_else(|| panic!("{action:?} has no chord"));
    let key = match chord.cap {
        Cap::Char(c) => Key::Command(c),
        Cap::Enter => Key::Enter,
        Cap::Left => Key::Left,
        Cap::Right => Key::Right,
        Cap::Up => Key::Up,
        Cap::Down => Key::Down,
        Cap::Home => Key::Home,
        Cap::End => Key::End,
        Cap::PageUp => Key::PageUp,
        Cap::PageDown => Key::PageDown,
        Cap::Insert => Key::Insert,
        Cap::Function(n) => Key::Function(n),
    };
    // Rune's `cmd` is Ctrl off macOS; the table names Super there.
    let apple = cfg!(any(target_os = "macos", target_os = "ios"));
    KeyEvent {
        key,
        mods: Mods {
            cmd: (apple && chord.command) || (!apple && chord.ctrl),
            logo: !apple && chord.command,
            ctrl: chord.ctrl,
            alt: chord.alt,
            shift: chord.shift,
        },
    }
}

#[test]
fn a_chord_reaches_its_command() {
    for action in [
        Shortcut::Palette,
        Shortcut::Settings,
        Shortcut::NextTab,
        Shortcut::ZoomPane,
    ] {
        let KeyEvent { ref key, mods } = chord(action);
        assert_eq!(
            crate::keys::shortcut(key, mods, None),
            Some(action),
            "{key:?} {mods:?}"
        );
    }
}
