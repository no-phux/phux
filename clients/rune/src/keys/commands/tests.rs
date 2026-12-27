use rune::{Key, Mods};

use super::*;
use crate::keys::shortcut;

/// The press a chord describes, as Rune reports it here.
fn press(chord: Chord) -> (Key, Mods) {
    let mods = Mods {
        cmd: chord.command || (chord.ctrl && !cfg!(target_os = "macos")),
        ctrl: chord.ctrl,
        alt: chord.alt,
        shift: chord.shift,
        logo: chord.command,
    };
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
    (key, mods)
}

#[test]
fn every_listed_chord_reaches_its_action() {
    for command in COMMANDS {
        for chord in command.chords() {
            let (key, mods) = press(*chord);
            assert_eq!(
                shortcut(&key, mods, None),
                Some(command.action),
                "{chord:?}"
            );
        }
    }
}

#[test]
fn every_shortcut_has_a_row() {
    // The generated list includes Tab(0); check the other eight slots too.
    let tabs = (1..9).map(Shortcut::Tab);
    for action in crate::keys::EVERY_SHORTCUT.iter().copied().chain(tabs) {
        assert!(command(action).is_some(), "{action:?}");
    }
}

#[test]
fn option_semicolon_inserts_a_path_though_it_types_a_character() {
    let mods = Mods {
        alt: true,
        ..Mods::default()
    };
    let typed = Key::Text("…".to_owned());
    let at = Some(rune::PhysicalKeyCode::Semicolon);
    if cfg!(target_os = "macos") {
        assert_eq!(shortcut(&typed, mods, at), Some(Shortcut::InsertPath));
    }
    let other = Some(rune::PhysicalKeyCode::KeyA);
    assert_eq!(shortcut(&Key::Text("å".to_owned()), mods, other), None);
}

#[test]
fn no_chord_means_two_things() {
    let all: Vec<_> = COMMANDS.iter().flat_map(Command::chords).collect();
    for (at, chord) in all.iter().enumerate() {
        assert!(!all[at + 1..].contains(chord), "{chord:?}");
    }
}

#[test]
fn every_mac_chord_is_an_accelerator() {
    for chord in COMMANDS.iter().flat_map(|command| command.mac) {
        let parsed = chord.accelerator().parse::<rune::Shortcut>();
        assert!(parsed.is_ok(), "{chord:?}");
    }
}

#[test]
fn labels_read_as_each_platform_writes_them() {
    assert_eq!(m('w').shift().mac_label(), "⇧⌘W");
    assert_eq!(l('w').alt().linux_label(), "Ctrl+Alt+Shift+W");
    assert_eq!(
        Chord::ctrl(Cap::PageDown).shift().linux_label(),
        "Ctrl+Shift+PgDn"
    );
}

#[test]
fn linux_chords_never_touch_plain_ctrl_letters() {
    // Ctrl-C and its kin belong to the shell.
    for chord in COMMANDS.iter().flat_map(|command| command.linux) {
        assert!(
            chord.shift || chord.alt || !matches!(chord.cap, Cap::Char(_)),
            "{chord:?}"
        );
    }
}

#[test]
fn config_keys_add_a_chord_take_one_away_and_pass_over_an_unknown_name() {
    let keys = [
        ("Shift+Cmd+J", "split-right"),
        ("cmd+d", "none"),
        ("cmd+y", "zoom-pane"),
        ("ctrl+9", "tab-3"),
        ("shift+pageup", "scroll-page-up"),
        ("cmd+home", "scroll-top"),
        ("cmd+u", "next-slot-tab"),
    ]
    .into_iter()
    .map(|(chord, name)| (chord.to_owned(), name.to_owned()))
    .collect();
    let (user, problems) = Keymap::read(&keys, true);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(user.action(Chord::cmd(Cap::Char('y'))), None);
    assert_eq!(
        user.action(Chord::cmd(Cap::Char('j')).shift()),
        Some(Shortcut::SplitRight)
    );
    assert_eq!(user.action(Chord::cmd(Cap::Char('d'))), None);
    assert_eq!(
        user.action(Chord::ctrl(Cap::Char('9'))),
        Some(Shortcut::Tab(2))
    );
    assert_eq!(
        user.action(Chord::shifted(Cap::PageUp)),
        Some(Shortcut::ScrollPageUp)
    );
    // The name before `scroll-to-top` still binds.
    assert_eq!(
        user.action(Chord::cmd(Cap::Home)),
        Some(Shortcut::ScrollToTop)
    );
    // The commands' pane and host words bind as well as their ids.
    for (name, action) in [
        ("close-pane", Shortcut::CloseTerminal),
        ("next-pane", Shortcut::NextTerminal),
        ("previous-pane", Shortcut::PreviousTerminal),
        ("next-pane-in-session", Shortcut::NextTerminalInSession),
        (
            "previous-pane-in-session",
            Shortcut::PreviousTerminalInSession,
        ),
        ("hosts", Shortcut::Machines),
    ] {
        let (aliased, problems) =
            Keymap::read(&[("ctrl+alt+u".to_owned(), name.to_owned())].into(), true);
        assert!(problems.is_empty(), "{name}: {problems:?}");
        let chord = Chord::ctrl(Cap::Char('u')).alt();
        assert_eq!(aliased.action(chord), Some(action), "{name}");
    }
    // So does the split's tab under its name before `next-split-tab`.
    assert_eq!(
        user.action(Chord::cmd(Cap::Char('u'))),
        Some(Shortcut::NextSplitTab)
    );
    // Without the built-in chords only yours act, and the palette and
    // Settings until you bind them.
    let first = |action| command(action).expect("a row").chords()[0];
    let user = Keymap::new(&keys, false);
    assert_eq!(user.action(first(Shortcut::NewTerminal)), None);
    let palette = first(Shortcut::Palette);
    assert_eq!(user.action(palette), Some(Shortcut::Palette));
    let rebound = Keymap::new(&[("cmd+y".to_owned(), "palette".to_owned())].into(), false);
    assert_eq!(rebound.action(palette), None);
    assert_eq!(
        rebound.action(Chord::cmd(Cap::Char('y'))),
        Some(Shortcut::Palette)
    );
    // Every command has a name, and no two share one.
    let mut ids: Vec<String> = COMMANDS.iter().map(|command| id(command.action)).collect();
    ids.sort();
    let count = ids.len();
    ids.dedup();
    assert_eq!(ids.len(), count);
}

/// The string lint for the chrome's casing: every in-app command label is
/// sentence case, acronyms and proper nouns kept (the menu bar keeps
/// `title`'s Title Case).
#[test]
fn in_app_labels_are_sentence_case() {
    assert_eq!(
        sentence_case("Copy Settings as TOML"),
        "Copy settings as TOML"
    );
    assert_eq!(sentence_case("Open Galaxy"), "Open Galaxy");
    assert_eq!(
        sentence_case("Jump to What Needs You"),
        "Jump to what needs you"
    );
    for command in COMMANDS {
        let label = command.label();
        for word in label.split(' ').skip(1) {
            let bare = word.trim_matches(|c: char| !c.is_alphanumeric());
            let capital = bare.chars().next().is_some_and(char::is_uppercase);
            let acronym = bare.len() > 1 && bare.chars().all(|c| !c.is_lowercase());
            assert!(
                !capital || acronym || PROPER.contains(&bare),
                "{label:?}: {word:?} is Title Case"
            );
        }
    }
}

#[test]
fn builtin_effective_display_and_dispatch_remove_a_rebound_default() {
    let old = command(Shortcut::NewTerminal).unwrap().chords()[0];
    let keys = Keymap::new(
        &std::collections::BTreeMap::from([
            (old.accelerator(), "none".into()),
            ("ctrl+alt+x".into(), id(Shortcut::NewTerminal)),
        ]),
        true,
    );
    assert_eq!(keys.action(old), None);
    assert_eq!(
        keys.action(Chord::ctrl(Cap::Char('x')).alt()),
        Some(Shortcut::NewTerminal)
    );
    assert_eq!(keys.chords(Shortcut::NewTerminal), ["ctrl+alt+x"]);
    assert!(!keys.hint(Shortcut::NewTerminal).is_empty());
}
