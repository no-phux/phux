use std::sync::Arc;

use phux_client_runtime::Client;
use phux_protocol::wire::frame::FrameKind;
use rune::{Key, KeyEvent, Mods, Runtime};

use crate::desk::Desk;
use crate::keys::Keymap;
use crate::test_support::{input_fixture, sent};

fn bind(rt: &mut Runtime<Desk>, pairs: &[(&str, &str)]) {
    let mut file = phux_config_core::RuneCfg::default();
    for (key, name) in pairs {
        file.keys
            .chords
            .insert((*key).to_owned(), (*name).to_owned());
    }
    rt.update(|d, _| d.features.keys = Keymap::from_file(&file));
}

pub(crate) fn key(rt: &mut Runtime<Desk>, key: Key, ctrl: bool) {
    let mods = Mods {
        ctrl,
        ..Mods::default()
    };
    rt.update(|d, tx| {
        d.key(&KeyEvent { key, mods }, tx);
    });
}

fn typed_keys(client: &Arc<Client>) -> usize {
    (sent(client).into_iter())
        .filter(|frame| matches!(frame, FrameKind::InputKey { .. }))
        .count()
}

#[test]
fn ctrl_b_then_v_runs_split_right() {
    let (client, mut rt) = input_fixture();
    bind(&mut rt, &[("ctrl+b>v", "split-right")]);
    sent(&client);
    key(&mut rt, Key::Text("b".into()), true);
    assert_eq!(typed_keys(&client), 0, "the first key waits");
    assert_eq!(rt.state.features.typing.typed, ["ctrl+b"]);
    assert!(rt.state.connection.pending_splits.is_empty());
    key(&mut rt, Key::Text("v".into()), false);
    assert_eq!(typed_keys(&client), 0, "the second key runs, never types");
    assert!(rt.state.features.typing.typed.is_empty());
    let dirs: Vec<_> = (rt.state.connection.pending_splits.values())
        .filter_map(|(_, split)| split.as_ref().map(|(_, dir)| *dir))
        .collect();
    assert_eq!(dirs, [phux_client_core::layout::SplitDir::Horizontal]);
}

#[test]
fn an_unbound_follower_cancels_and_reaches_the_terminal() {
    let (client, mut rt) = input_fixture();
    bind(&mut rt, &[("ctrl+b>v", "split-right")]);
    sent(&client);
    key(&mut rt, Key::Text("b".into()), true);
    key(&mut rt, Key::Text("x".into()), false);
    assert!(
        rt.state.features.typing.typed.is_empty(),
        "the sequence is over"
    );
    assert_eq!(typed_keys(&client), 1, "x is typed as if nothing waited");
    assert!(rt.state.connection.pending_splits.is_empty());
    key(&mut rt, Key::Text("b".into()), true);
    key(&mut rt, Key::Escape, false);
    assert!(rt.state.features.typing.typed.is_empty());
    assert_eq!(typed_keys(&client), 0, "Escape only leaves the sequence");
    key(&mut rt, Key::Text("v".into()), false);
    assert_eq!(typed_keys(&client), 1, "v alone types");
}

#[test]
fn which_key_shows_after_its_delay_and_never_for_a_fast_sequence() {
    let (_client, mut rt) = input_fixture();
    let mut file = phux_config_core::RuneCfg {
        which_key_delay_ms: Some(400),
        ..Default::default()
    };
    for (k, name) in [("ctrl+b>v", "split-right"), ("ctrl+b>%", "split-down")] {
        file.keys.chords.insert(k.to_owned(), name.to_owned());
    }
    rt.update(|d, _| d.features.keys = Keymap::from_file(&file));
    let start = rt.state.clock;
    key(&mut rt, Key::Text("b".into()), true);
    let due = rt.state.features.typing.due;
    assert!(due > start, "due {due} after {start}");
    assert!(!rt.state.which_key_due(due - 0.1), "not before the delay");
    key(&mut rt, Key::Text("v".into()), false);
    assert!(
        !rt.state.which_key_due(due + 1.0),
        "a fast sequence never shows it"
    );
    key(&mut rt, Key::Text("b".into()), true);
    let due = rt.state.features.typing.due;
    assert!(rt.state.which_key_due(due), "once its delay has passed");
    rt.frame(0.1);
    assert!(
        rt.find("which-key").is_some(),
        "the panel lists what can follow"
    );
    key(&mut rt, Key::Escape, false);
    rt.frame(1.0);
    assert!(!rt.state.features.typing.shown, "Escape takes it down");
}
