use super::*;
use rune::Mods;

fn keys(pairs: &[(&str, &str)]) -> phux_config_core::RuneKeys {
    let mut keys = phux_config_core::RuneKeys::default();
    for (key, name) in pairs {
        keys.chords.insert((*key).to_owned(), (*name).to_owned());
    }
    keys
}

fn typed(steps: &[&str]) -> Vec<String> {
    steps.iter().map(|s| step(s).unwrap()).collect()
}

fn press(key: Key, mods: Mods) -> Option<String> {
    event_step(&KeyEvent { key, mods }, None, None)
}

const CTRL: Mods = Mods {
    shift: false,
    cmd: false,
    alt: false,
    ctrl: true,
    logo: false,
};

#[test]
fn steps_are_canonical_whatever_the_spelling() {
    assert_eq!(step("Ctrl+B").as_deref(), Some("ctrl+b"));
    assert_eq!(step("v").as_deref(), Some("v"));
    assert_eq!(step("%").as_deref(), Some("shift+5"));
    assert_eq!(step("V").as_deref(), Some("shift+v"));
    assert_eq!(step("esc").as_deref(), Some("escape"));
    assert_eq!(step("left").as_deref(), Some("left"));
    assert_eq!(step("ctrl+nothing"), None);
}

#[test]
fn a_press_spells_the_step_a_sequence_names() {
    let ctrl_b = Some("ctrl+b".to_owned());
    assert_eq!(press(Key::Text("b".into()), CTRL), ctrl_b, "a letter");
    assert_eq!(
        press(Key::Text("\u{2}".into()), CTRL),
        ctrl_b,
        "its control char"
    );
    assert_eq!(press(Key::Command('b'), CTRL), ctrl_b, "a command letter");
    assert_eq!(
        press(Key::Text("v".into()), Mods::default()).as_deref(),
        Some("v")
    );
    assert_eq!(
        press(Key::Text("%".into()), Mods::default()).as_deref(),
        Some("shift+5")
    );
    assert_eq!(press(Key::Left, Mods::default()).as_deref(), Some("left"));
    assert_eq!(
        press(Key::Escape, Mods::default()).as_deref(),
        Some("escape")
    );
}

#[test]
fn sequences_wait_run_or_miss() {
    let bound = keys(&[
        ("ctrl+b>v", "split-right"),
        ("ctrl+b>%", "split-down"),
        ("ctrl+b>w>n", "next-tab"),
        ("cmd+d", "none"),
    ]);
    let (seq, problems) = Sequences::read(&bound, None);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(seq.delay_ms, WHICH_KEY_DELAY_MS);
    assert_eq!(seq.next(&typed(&["ctrl+b"])), Next::More);
    assert_eq!(
        seq.next(&typed(&["ctrl+b", "v"])),
        Next::Done(&Target::Run(Shortcut::SplitRight))
    );
    assert_eq!(
        seq.next(&typed(&["ctrl+b", "shift+5"])),
        Next::Done(&Target::Run(Shortcut::SplitDown))
    );
    assert_eq!(seq.next(&typed(&["ctrl+b", "w"])), Next::More);
    assert_eq!(seq.next(&typed(&["ctrl+b", "x"])), Next::Miss);
    assert_eq!(seq.next(&typed(&["v"])), Next::Miss);
    let next: Vec<_> = (seq.followers(&typed(&["ctrl+b"])).into_iter())
        .map(|(key, target)| (key, target.map(Target::title)))
        .collect();
    assert_eq!(
        next,
        [
            ("shift+5".to_owned(), Some("Split Down".to_owned())),
            ("v".to_owned(), Some("Split Right".to_owned())),
            ("w".to_owned(), None),
        ]
    );
    let spelled: Vec<_> = seq.spelled(Shortcut::SplitRight).collect();
    assert_eq!(spelled, ["ctrl+b>v"]);
}

#[test]
fn modes_and_their_problems_are_read() {
    let mut bound = keys(&[
        ("ctrl+b>r", "enter-mode:resize"),
        ("ctrl+b>q", "enter-mode:missing"),
        ("ctrl+b>z", "no-such-command"),
        ("ctrl+b", "split-right"),
        ("ctrl+b>>", "split-right"),
    ]);
    let resize = [
        ("left", "resize-left"),
        ("Enter", "exit-mode"),
        ("ctrl+?", "none"),
    ];
    let resize = resize.map(|(k, v)| (k.to_owned(), v.to_owned()));
    bound.modes.insert("resize".to_owned(), resize.into());
    let (seq, problems) = Sequences::read(&bound, Some(150));
    assert_eq!(seq.delay_ms, 150);
    let mode = seq.mode("resize").unwrap();
    assert!(mode.contains(&("left".to_owned(), Target::Run(Shortcut::ResizeLeft))));
    assert!(mode.contains(&("enter".to_owned(), Target::ExitMode)));
    let said = problems.join("\n");
    for expected in [
        "enter-mode:missing: no [rune.keys.modes.missing]",
        "ctrl+b>z: no command named no-such-command",
        "ctrl+b>>: invalid key sequence",
        "modes.resize.ctrl+?: invalid key",
    ] {
        assert!(said.contains(expected), "{expected} in {said}");
    }
}

#[test]
fn effective_keys_show_a_sequence_as_its_keys_apart() {
    let file = phux_config_core::RuneCfg {
        keys: keys(&[("ctrl+b>v", "split-right"), ("cmd+d", "none")]),
        ..Default::default()
    };
    let map = crate::keys::Keymap::from_file(&file);
    assert!(
        map.chords(Shortcut::SplitRight)
            .contains(&"ctrl+b>v".to_owned())
    );
    let shown = map.hints(Shortcut::SplitRight);
    let expected = format!(
        "{} {}",
        crate::keys::display("ctrl+b"),
        crate::keys::display("v")
    );
    assert!(shown.ends_with(&expected), "{shown}");
    let mac = if cfg!(target_os = "macos") {
        "⌃B V"
    } else {
        "Ctrl+B V"
    };
    assert_eq!(crate::keys::display("ctrl+b>v"), mac);
    assert!(crate::keys::bind(&file.keys, true).is_empty());
}
