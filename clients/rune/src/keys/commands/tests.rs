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

/// Names every variant twice: as a list to walk, and as a match that stops
/// compiling when a new variant is missing from it.
macro_rules! every_shortcut {
    ($($variant:ident),* $(,)?) => {
        const EVERY_SHORTCUT: &[Shortcut] = &[$(Shortcut::$variant),*];

        const fn _is_listed(action: Shortcut) {
            match action {
                $(Shortcut::$variant)|* | Shortcut::Tab(_) => {}
            }
        }
    };
}

every_shortcut!(
    Copy,
    Paste,
    NewTerminal,
    NewSession,
    NewWindow,
    NextTerminal,
    PreviousTerminal,
    NextTerminalInSession,
    PreviousTerminalInSession,
    NextSplitTab,
    PreviousSplitTab,
    NextSession,
    PreviousSession,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    InterfaceBigger,
    InterfaceSmaller,
    InterfaceReset,
    ScrollToTop,
    ScrollToBottom,
    ScrollPageUp,
    ScrollPageDown,
    ScrollHalfPageUp,
    ScrollHalfPageDown,
    ClearSelection,
    Palette,
    ToggleSidebar,
    JumpToAttention,
    SplitRight,
    SplitDown,
    SplitOnHost,
    ZoomPane,
    CloseTerminal,
    CloseTab,
    CloseOtherTabs,
    CloseTabsToRight,
    BreakPaneToTab,
    CloseOtherPanes,
    ReopenClosedTab,
    NextTab,
    PreviousTab,
    FocusLeft,
    ResizeLeft,
    ResizeRight,
    ResizeUp,
    ResizeDown,
    FocusRight,
    FocusUp,
    FocusDown,
    Find,
    FindNext,
    FindPrevious,
    FindSelection,
    CopyMode,
    CopyConfig,
    RestoreSessions,
    ReviewRawRelaunch,
    Inbox,
    Changes,
    Popup,
    Galaxy,
    Settings,
    ChangeTheme,
    SwitchSession,
    InsertPath,
    Screenshot,
    QuickLook,
    RenameSession,
    RenameTab,
    LockTab,
    CloseSession,
    CheckForUpdates,
    InstallUpdate,
    Machines,
    WhatWorksHere,
    PairPhone,
    RetryConnection,
    CopyDiagnostics,
    ToggleFullScreen,
    KeyboardShortcuts,
    EssentialShortcuts,
    GetStarted,
    SelectAll,
    PromptUp,
    PromptDown,
    Bare,
    DisplayPanes,
    FocusSidebar,
    SyncPanes,
    LastPane,
    LastTab,
    FocusNextRegion,
    FocusPreviousRegion,
    MoveTabLeft,
    MoveTabRight,
    MoveSessionUp,
    MoveSessionDown,
);

/// An essential with no chord here would teach a key that does nothing.
#[test]
fn every_essential_has_a_chord_on_both_platforms() {
    for action in ESSENTIALS {
        let command = command(*action).unwrap_or_else(|| panic!("{action:?} has no row"));
        assert!(!command.mac.is_empty(), "{action:?} has no macOS chord");
        assert!(!command.linux.is_empty(), "{action:?} has no Linux chord");
    }
    for (i, action) in ESSENTIALS.iter().enumerate() {
        assert!(
            !ESSENTIALS[..i].contains(action),
            "{action:?} is listed twice"
        );
    }
}

#[test]
fn every_shortcut_has_a_row() {
    let tabs = (0..9).map(Shortcut::Tab);
    for action in EVERY_SHORTCUT.iter().copied().chain(tabs) {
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
fn config_keys_add_a_chord_take_one_away_and_report_a_bad_name() {
    let keys = [
        ("Shift+Cmd+J", "split-right"),
        ("cmd+d", "none"),
        ("cmd+y", "no-such-thing"),
        ("ctrl+9", "tab-3"),
        ("shift+pageup", "scroll-page-up"),
        ("cmd+home", "scroll-top"),
        ("cmd+u", "next-slot-tab"),
    ]
    .into_iter()
    .map(|(chord, name)| (chord.to_owned(), name.to_owned()))
    .collect();
    let (user, problems) = user_keys(&keys);
    assert_eq!(problems, ["cmd+y: no command named no-such-thing"]);
    assert_eq!(
        lookup(&user, true, Chord::cmd(Cap::Char('j')).shift()),
        Some(Shortcut::SplitRight)
    );
    assert_eq!(lookup(&user, true, Chord::cmd(Cap::Char('d'))), None);
    assert_eq!(
        lookup(&user, true, Chord::ctrl(Cap::Char('9'))),
        Some(Shortcut::Tab(2))
    );
    assert_eq!(
        lookup(&user, true, Chord::shifted(Cap::PageUp)),
        Some(Shortcut::ScrollPageUp)
    );
    // The name before `scroll-to-top` still binds.
    assert_eq!(
        lookup(&user, true, Chord::cmd(Cap::Home)),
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
        let (aliased, problems) = user_keys(&[("ctrl+alt+u".to_owned(), name.to_owned())].into());
        assert!(problems.is_empty(), "{name}: {problems:?}");
        let chord = Chord::ctrl(Cap::Char('u')).alt();
        assert_eq!(lookup(&aliased, true, chord), Some(action), "{name}");
    }
    // So does the split's tab under its name before `next-split-tab`.
    assert_eq!(
        lookup(&user, true, Chord::cmd(Cap::Char('u'))),
        Some(Shortcut::NextSplitTab)
    );
    // Without the built-in chords only yours act, and the palette and
    // Settings until you bind them.
    let first = |action| command(action).expect("a row").chords()[0];
    assert_eq!(lookup(&user, false, first(Shortcut::NewTerminal)), None);
    let palette = first(Shortcut::Palette);
    assert_eq!(lookup(&user, false, palette), Some(Shortcut::Palette));
    let (rebound, _) = user_keys(&[("cmd+y".to_owned(), "palette".to_owned())].into());
    assert_eq!(lookup(&rebound, false, palette), None);
    assert_eq!(
        lookup(&rebound, false, Chord::cmd(Cap::Char('y'))),
        Some(Shortcut::Palette)
    );
    // Every command has a name, and no two share one.
    let mut ids: Vec<String> = COMMANDS.iter().map(|command| id(command.action)).collect();
    ids.sort();
    let count = ids.len();
    ids.dedup();
    assert_eq!(ids.len(), count);
}

/// ⌘N is a new window, as in every Mac app, and ⌘⇧N a session; binding
/// `cmd+n` to `new-session` (docs/keys.md) brings the old chord back.
#[cfg(target_os = "macos")]
#[test]
fn command_n_opens_a_window_and_can_go_back_to_sessions() {
    assert_eq!(id(Shortcut::NewWindow), "new-window");
    let n = Chord::cmd(Cap::Char('n'));
    assert_eq!(command(Shortcut::NewWindow).expect("a row").mac, [n]);
    assert_eq!(
        command(Shortcut::NewSession).expect("a row").mac,
        [n.shift()]
    );
    assert_eq!(lookup(&[], true, n), Some(Shortcut::NewWindow));
    assert_eq!(lookup(&[], true, n.shift()), Some(Shortcut::NewSession));
    let (back, problems) = user_keys(&[("cmd+n".to_owned(), "new-session".to_owned())].into());
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(lookup(&back, true, n), Some(Shortcut::NewSession));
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
