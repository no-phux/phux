//! What the which-key panel says: the keys as they are typed, a heading
//! that reads as a sentence, and nested groups named by their family.

use rune::{Key, KeyEvent, Mods, Runtime};

use crate::desk::Desk;
use crate::keys::Keymap;

/// The panel's words, in order, after `ctrl+b` with `binds` bound.
fn panel(binds: &[(&str, &str)]) -> Vec<String> {
    let (_client, mut rt) = crate::test_support::input_fixture();
    let mut file = phux_config_core::RuneCfg::default();
    for (key, name) in binds {
        file.keys
            .chords
            .insert((*key).to_owned(), (*name).to_owned());
    }
    rt.update(|d, _| d.features.keys = Keymap::from_file(&file));
    let mods = Mods {
        ctrl: true,
        ..Mods::default()
    };
    rt.update(|d, tx| {
        d.key(
            &KeyEvent {
                key: Key::Text("b".into()),
                mods,
            },
            tx,
        );
    });
    let due = rt.state.features.typing.due;
    assert!(rt.state.which_key_due(due));
    rt.frame(0.1);
    words(&rt)
}

fn words(rt: &Runtime<Desk>) -> Vec<String> {
    let elements = rt.elements();
    let card = (elements.iter())
        .find(|e| e.key.as_deref() == Some("which-key"))
        .expect("the panel")
        .path
        .clone();
    (elements.iter())
        .filter(|e| !e.exiting && e.path.starts_with(&card))
        .filter_map(|e| e.text.clone())
        .collect()
}

#[test]
fn printable_keys_show_what_they_type_and_chords_their_glyphs() {
    let said = panel(&[
        ("ctrl+b>v", "split-right"),
        ("ctrl+b>%", "split-down"),
        ("ctrl+b>V", "zoom-pane"),
    ]);
    let ctrl_b = crate::keys::display("ctrl+b");
    assert_eq!(said[0], format!("After {ctrl_b}"), "{said:?}");
    for key in ["v", "%", "V"] {
        assert!(said.iter().any(|w| w == key), "{key} in {said:?}");
    }
    assert!(
        !said.iter().any(|w| w.contains('⇧')),
        "no Shift glyph for a typed character: {said:?}"
    );
}

#[test]
fn a_nested_group_is_named_by_its_family() {
    let said = panel(&[
        ("ctrl+b>w>n", "next-tab"),
        ("ctrl+b>w>p", "previous-tab"),
        ("ctrl+b>x>n", "next-tab"),
        ("ctrl+b>x>v", "split-right"),
    ]);
    assert!(said.iter().any(|w| w == "Window…"), "{said:?}");
    assert!(
        said.iter().any(|w| w == "More…"),
        "a group of mixed families stays More…: {said:?}"
    );
}

#[test]
fn a_step_reads_as_the_key_a_person_presses() {
    use crate::keys::sequence::key_label;
    assert_eq!(key_label("v"), "v");
    assert_eq!(key_label("shift+v"), "V");
    assert_eq!(key_label("shift+5"), "%");
    assert_eq!(key_label("shift+/"), "?");
    assert_eq!(key_label("ctrl+b"), crate::keys::display("ctrl+b"));
    assert_eq!(key_label("left"), crate::keys::display("left"));
    assert_eq!(key_label("space"), crate::keys::display("space"));
}
