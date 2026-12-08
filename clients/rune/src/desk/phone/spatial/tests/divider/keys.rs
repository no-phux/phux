//! A `[rune.keys]` resize mode moves the focused pane's divider with plain
//! arrows, privately like a drag, until Escape leaves the mode.

use super::*;
use rune::{Key, KeyEvent, Mods};

fn press(rt: &mut rune::Runtime<Desk>, key: Key, ctrl: bool) {
    let mods = Mods {
        ctrl,
        ..Mods::default()
    };
    rt.update(|d, tx| {
        d.key(&KeyEvent { key, mods }, tx);
    });
}

#[test]
fn a_resize_mode_moves_the_divider_until_escape() {
    let (client, mut rt) = fixture(false);
    let mut file = phux_config_core::RuneCfg::default();
    file.keys
        .chords
        .insert("ctrl+b>r".to_owned(), "enter-mode:resize".to_owned());
    let mode = [
        ("left", "resize-left"),
        ("right", "resize-right"),
        ("up", "resize-up"),
        ("down", "resize-down"),
    ];
    let mode = mode.map(|(k, v)| (k.to_owned(), v.to_owned()));
    file.keys.modes.insert("resize".to_owned(), mode.into());
    rt.update(|d, _| d.features.keys = crate::keys::Keymap::from_file(&file));
    let Some(LayoutNode::Split { dir, .. }) = stored(&client).groups[0].state.tree.clone() else {
        panic!("a split")
    };
    let (back, ahead) = if dir == phux_client_core::layout::SplitDir::Horizontal {
        (Key::Left, Key::Right)
    } else {
        (Key::Up, Key::Down)
    };
    let start = ratio(&rt);
    press(&mut rt, Key::Text("b".into()), true);
    press(&mut rt, Key::Text("r".into()), false);
    assert_eq!(rt.state.features.typing.mode.as_deref(), Some("resize"));
    press(&mut rt, ahead.clone(), false);
    press(&mut rt, ahead.clone(), false);
    press(&mut rt, back, false);
    poll(&mut rt);
    assert!(
        (ratio(&rt) - (start + 0.05)).abs() < 1e-4,
        "{start} to {}",
        ratio(&rt)
    );
    rt.frame(0.1);
    assert!(rt.find("which-key").is_some(), "the mode says it is on");
    press(&mut rt, Key::Escape, false);
    assert_eq!(rt.state.features.typing.mode, None, "Escape leaves");
    press(&mut rt, ahead, false);
    poll(&mut rt);
    assert!(
        (ratio(&rt) - (start + 0.05)).abs() < 1e-4,
        "arrows are arrows again"
    );
    no_write(&client, &rt);
}
