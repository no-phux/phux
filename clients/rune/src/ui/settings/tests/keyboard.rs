//! Settings → Keyboard: each command's shortcut is a recorder that saves
//! to `[rune.keys]`, asks before taking a chord from another command or a
//! plugin action, and gives its default back, leaving sequences alone.

use rune::{PhysicalInput, PhysicalKeyCode};

use super::*;
use crate::keys::{Shortcut, command, display};
use crate::ui::shows;

/// A Keyboard page whose saves go to a file of the test's own.
fn keyboard(name: &str) -> (Runtime<Desk>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("rune-keyboard-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temp dir");
    let path = dir.join("config.toml");
    std::fs::write(&path, "# mine\n").expect("a config file");
    let mut rt = runtime((1100.0, 720.0), false);
    let saved = path.clone();
    rt.update(move |d, tx| {
        tx.instant();
        d.settings_ui.keyboard.path = Some(saved);
        d.settings_category(Category::Keyboard);
    });
    rt.frame(0.0);
    (rt, path)
}

/// The key `[rune.keys]` names `action` by.
fn id(action: Shortcut) -> String {
    crate::keys::command_id(action)
}

/// Click `action`'s recorder and press `key` with `mods`.
fn record(rt: &mut Runtime<Desk>, action: Shortcut, key: PhysicalKeyCode, mods: Mods) {
    let target = format!("key-{}", id(action));
    rt.update(|_, tx| tx.scroll_into_view(&target));
    rt.frame(1.0);
    let (x, y) = rt
        .find(&target)
        .unwrap_or_else(|| panic!("missing {target}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    assert!(rt.state.settings_ui.keyboard.recorders[&id(action)].is_recording());
    rt.physical_input(PhysicalInput::Key {
        key,
        mods,
        pressed: true,
        repeat: false,
        text: None,
        consumed_mods: Mods::default(),
    });
    rt.frame(0.0);
}

fn press(rt: &mut Runtime<Desk>, key: &str) {
    rt.update(|_, tx| tx.scroll_into_view(key));
    rt.frame(1.0);
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}

/// The primary modifier: ⌘ on macOS, Super elsewhere, as `cmd` spells it.
const fn primary() -> Mods {
    Mods {
        shift: false,
        cmd: cfg!(target_os = "macos"),
        alt: false,
        ctrl: false,
        logo: !cfg!(target_os = "macos"),
    }
}

/// The chord `primary()` and a letter make, as `[rune.keys]` spells it.
fn spelled(key: &str) -> String {
    format!("super+{key}")
}

fn file(path: &std::path::Path) -> String {
    std::fs::read_to_string(path).expect("the config file")
}

#[test]
fn recording_a_chord_rebinds_and_updates_hints() {
    let (mut rt, path) = keyboard("record");
    let before = rt.state.features.keys.hint(Shortcut::CloseTab);
    assert!(!before.is_empty(), "Close Tab starts with its own chord");
    record(
        &mut rt,
        Shortcut::CloseTab,
        PhysicalKeyCode::KeyU,
        primary(),
    );
    let keys = &rt.state.features.keys;
    assert_eq!(keys.hint(Shortcut::CloseTab), display(&spelled("u")));
    assert_eq!(
        keys.hints(Shortcut::CloseTab),
        display(&spelled("u")),
        "it moved"
    );
    let written = file(&path);
    assert!(
        written.starts_with("# mine\n"),
        "the rest of the file stays: {written}"
    );
    assert!(written.contains("[rune.keys]"), "{written}");
    assert!(
        written.contains(&format!("\"{}\" = \"close-tab\"", spelled("u"))),
        "{written}"
    );
    assert!(
        written.contains("= \"none\""),
        "its old chord is let go: {written}"
    );
    let loaded = phux_config::loader::load_from(&path).expect("it loads");
    assert!(crate::keys::bind(&loaded.rune.keys, true).is_empty());
    assert_eq!(
        rt.state
            .recorded_chord(Shortcut::CloseTab)
            .map(|c| c.to_string()),
        Some(spelled("u"))
    );
    rt.frame(1.0);
    assert!(
        rt.find(&format!("key-restore-{}", id(Shortcut::CloseTab)))
            .is_some()
    );
}

#[test]
fn conflict_asks_before_stealing() {
    let (mut rt, path) = keyboard("conflict");
    let owner = Shortcut::SplitRight;
    let taken = rt
        .state
        .recorded_chord(owner)
        .expect("Split Right has a chord");
    let code = taken_key(&taken);
    let mods = shortcut_mods(&taken.to_string());
    record(&mut rt, Shortcut::CloseTab, code, mods);
    assert!(
        shows(&rt, "Already used by Split Right. Use it here instead?"),
        "the row asks first"
    );
    assert!(
        shows(&rt, "is used by Split Right."),
        "the recorder says why"
    );
    assert_eq!(file(&path), "# mine\n", "nothing is saved yet");
    assert_eq!(
        rt.state.features.keys.owner_of(&taken.to_string()),
        Some(owner)
    );

    press(&mut rt, "key-keep");
    assert_eq!(rt.state.settings_ui.keyboard.conflict, None);
    assert_eq!(file(&path), "# mine\n", "Keep Previous changes nothing");

    record(&mut rt, Shortcut::CloseTab, code, mods);
    press(&mut rt, "key-use-new");
    let keys = &rt.state.features.keys;
    assert_eq!(keys.owner_of(&taken.to_string()), Some(Shortcut::CloseTab));
    assert!(keys.hint(owner).is_empty(), "Split Right gave it up");
    let written = file(&path);
    let new = format!("\"{taken}\" = \"close-tab\"");
    assert!(written.contains(&new), "{written}");
    let old = command(Shortcut::CloseTab).unwrap().defaults();
    assert!(
        written.contains(&format!("\"{}\" = \"none\"", old[0])),
        "{written}"
    );
    rt.frame(1.0);
    assert!(!shows(&rt, "Use it here instead?"), "answered");
    assert!(rt.state.customized(owner), "Split Right can have it back");
    rt.update(|d, _| d.restore_default_key(owner));
    assert_eq!(
        rt.state.features.keys.owner_of(&taken.to_string()),
        Some(owner)
    );
}

/// Write `lines` under `[rune.keys]` in `path` and take them in the window.
fn bind_lines(rt: &mut Runtime<Desk>, path: &std::path::Path, lines: &[(&str, &str)]) {
    use std::fmt::Write as _;
    let mut written = String::from("# mine\n[rune.keys]\n");
    for (chord, name) in lines {
        let _ = writeln!(written, "\"{chord}\" = \"{name}\"");
    }
    std::fs::write(path, written).expect("a config file");
    let chords = &mut rt.state.file.keys.chords;
    chords.extend(
        lines
            .iter()
            .map(|(c, n)| ((*c).to_owned(), (*n).to_owned())),
    );
    rt.update(|d, _| d.reload_keys());
    rt.frame(1.0);
}

#[test]
fn a_sequence_stays_through_record_backspace_and_restore() {
    let (mut rt, path) = keyboard("sequence");
    let sequence = "\"ctrl+b>v\" = \"split-right\"";
    bind_lines(&mut rt, &path, &[("ctrl+b>v", "split-right")]);
    assert!(
        !rt.state.customized(Shortcut::SplitRight),
        "a sequence alone is not a changed shortcut"
    );
    record(
        &mut rt,
        Shortcut::SplitRight,
        PhysicalKeyCode::KeyU,
        primary(),
    );
    let written = file(&path);
    assert!(written.contains(sequence), "recording keeps it: {written}");
    assert!(
        written.contains(&format!("\"{}\" = \"split-right\"", spelled("u"))),
        "{written}"
    );
    assert!(rt.state.file.keys.contains_key("ctrl+b>v"));

    rt.update(|d, _| d.restore_default_key(Shortcut::SplitRight));
    let written = file(&path);
    assert!(written.contains(sequence), "restoring keeps it: {written}");
    assert!(!written.contains(&spelled("u")), "{written}");
    assert!(!rt.state.customized(Shortcut::SplitRight));

    record(
        &mut rt,
        Shortcut::SplitRight,
        PhysicalKeyCode::Backspace,
        Mods::default(),
    );
    let written = file(&path);
    assert!(written.contains(sequence), "Backspace keeps it: {written}");
    assert!(written.contains("= \"none\""), "{written}");
}

#[test]
fn a_plugin_chord_asks_before_it_moves() {
    let (mut rt, path) = keyboard("plugin");
    let mine = spelled("j");
    bind_lines(&mut rt, &path, &[(mine.as_str(), "plugin:example/pick")]);
    record(
        &mut rt,
        Shortcut::CloseTab,
        PhysicalKeyCode::KeyJ,
        primary(),
    );
    assert!(
        shows(&rt, "Already used by pick (example). Use it here instead?"),
        "a configured plugin action asks first"
    );
    let line = format!("\"{mine}\" = \"plugin:example/pick\"");
    assert!(file(&path).contains(&line), "nothing is saved yet");
    press(&mut rt, "key-keep");
    assert!(file(&path).contains(&line), "Keep Previous changes nothing");

    record(
        &mut rt,
        Shortcut::CloseTab,
        PhysicalKeyCode::KeyJ,
        primary(),
    );
    press(&mut rt, "key-use-new");
    let written = file(&path);
    assert!(!written.contains(&line), "{written}");
    assert!(
        written.contains(&format!("\"{mine}\" = \"close-tab\"")),
        "{written}"
    );
    let keys = &rt.state.features.keys;
    assert_eq!(keys.owner_of(&mine), Some(Shortcut::CloseTab));
    assert_eq!(keys.plugin_owner(&mine), None);
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn a_plugin_default_chord_asks_by_the_action_title() {
    let (mut rt, path) = keyboard("plugin-default");
    let chord = spelled("o");
    rt.update(|d, _| {
        d.features.keys.plugin_default(&chord, "example", "pick");
        d.plugins
            .actions
            .catalog
            .push(phux_plugin::ConfiguredAction {
                plugin: "example".to_owned(),
                id: "pick".to_owned(),
                title: "Pick a File".to_owned(),
            });
    });
    rt.frame(1.0);
    record(
        &mut rt,
        Shortcut::CloseTab,
        PhysicalKeyCode::KeyO,
        primary(),
    );
    assert!(shows(
        &rt,
        "Already used by Pick a File. Use it here instead?"
    ));
    assert_eq!(file(&path), "# mine\n", "nothing is saved yet");
}

#[test]
fn restore_default_unsets_the_entry() {
    let (mut rt, path) = keyboard("restore");
    record(
        &mut rt,
        Shortcut::CloseTab,
        PhysicalKeyCode::KeyU,
        primary(),
    );
    assert!(rt.state.customized(Shortcut::CloseTab));
    rt.frame(1.0);
    press(&mut rt, &format!("key-restore-{}", id(Shortcut::CloseTab)));
    assert!(!rt.state.customized(Shortcut::CloseTab));
    let written = file(&path);
    assert!(!written.contains("close-tab"), "{written}");
    assert!(!written.contains("none"), "{written}");
    let default = command(Shortcut::CloseTab).unwrap().hint();
    assert_eq!(rt.state.features.keys.hint(Shortcut::CloseTab), default);
    assert!(
        rt.find(&format!("key-restore-{}", id(Shortcut::CloseTab)))
            .is_none()
    );
}

#[test]
fn backspace_takes_a_shortcut_away_and_the_system_keeps_its_own() {
    let (mut rt, path) = keyboard("clear");
    record(
        &mut rt,
        Shortcut::CloseTab,
        PhysicalKeyCode::Backspace,
        Mods::default(),
    );
    assert!(rt.state.features.keys.hint(Shortcut::CloseTab).is_empty());
    assert!(file(&path).contains("= \"none\""));
    if cfg!(target_os = "macos") {
        record(
            &mut rt,
            Shortcut::NewTerminal,
            PhysicalKeyCode::KeyQ,
            primary(),
        );
        assert!(shows(&rt, "The system keeps ⌘Q for itself."));
        assert!(!file(&path).contains("super+q"));
    }
}

#[test]
fn settings_search_finds_shortcuts_by_shortcut_and_keybinding() {
    let (mut rt, _) = keyboard("search");
    assert!(shows(&rt, "Backspace removes the shortcut."));
    for query in ["shortcut", "keybinding", "split right"] {
        rt.update(|d, _| d.settings_ui.query = rune::TextEdit::new(query));
        rt.frame(1.0);
        assert!(!shows(&rt, "Backspace removes the shortcut."));
        let groups = crate::ui::settings::entries::matching(&rt.state);
        assert!(
            groups
                .iter()
                .any(|(category, _)| *category == Category::Keyboard),
            "{query} finds the Keyboard rows"
        );
    }
    rt.update(|d, _| d.settings_ui.query = rune::TextEdit::new("split right"));
    rt.frame(1.0);
    assert!(
        rt.find(&format!("key-{}", id(Shortcut::SplitRight)))
            .is_some()
    );
}

#[test]
fn settings_keyboard_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    let mut camera = Camera::new(gpu, (1100, 720), "keyboard");
    let (mut rt, _) = keyboard("frames");
    camera.shoot(&mut rt, "");
    record(
        &mut rt,
        Shortcut::CloseTab,
        PhysicalKeyCode::KeyU,
        primary(),
    );
    camera.shoot(&mut rt, "-changed");
    let taken = rt
        .state
        .recorded_chord(Shortcut::SplitRight)
        .expect("a chord");
    record(
        &mut rt,
        Shortcut::NewTerminal,
        taken_key(&taken),
        shortcut_mods(&taken.to_string()),
    );
    camera.shoot(&mut rt, "-conflict");
}

/// The letter keys, A to Z.
const LETTERS: [PhysicalKeyCode; 26] = [
    PhysicalKeyCode::KeyA,
    PhysicalKeyCode::KeyB,
    PhysicalKeyCode::KeyC,
    PhysicalKeyCode::KeyD,
    PhysicalKeyCode::KeyE,
    PhysicalKeyCode::KeyF,
    PhysicalKeyCode::KeyG,
    PhysicalKeyCode::KeyH,
    PhysicalKeyCode::KeyI,
    PhysicalKeyCode::KeyJ,
    PhysicalKeyCode::KeyK,
    PhysicalKeyCode::KeyL,
    PhysicalKeyCode::KeyM,
    PhysicalKeyCode::KeyN,
    PhysicalKeyCode::KeyO,
    PhysicalKeyCode::KeyP,
    PhysicalKeyCode::KeyQ,
    PhysicalKeyCode::KeyR,
    PhysicalKeyCode::KeyS,
    PhysicalKeyCode::KeyT,
    PhysicalKeyCode::KeyU,
    PhysicalKeyCode::KeyV,
    PhysicalKeyCode::KeyW,
    PhysicalKeyCode::KeyX,
    PhysicalKeyCode::KeyY,
    PhysicalKeyCode::KeyZ,
];

/// The physical key of a chord such as `super+d`.
fn taken_key(chord: &rune::Shortcut) -> PhysicalKeyCode {
    let spelled = chord.to_string();
    let key = spelled.rsplit('+').next().expect("a key");
    let letter = key.chars().next().expect("a letter");
    assert!(
        key.len() == 1 && letter.is_ascii_lowercase(),
        "a letter chord: {spelled}"
    );
    LETTERS[usize::from(letter as u8 - b'a')]
}

/// The modifiers a canonical chord holds.
fn shortcut_mods(spelled: &str) -> Mods {
    let has = |m: &str| spelled.split('+').any(|part| part == m);
    Mods {
        shift: has("shift"),
        cmd: cfg!(target_os = "macos") && has("super"),
        alt: has("alt"),
        ctrl: has("ctrl"),
        logo: !cfg!(target_os = "macos") && has("super"),
    }
}
