//! The grid's words for a screen reader: none without one, and with one the
//! screen as the terminal's value.

use phux_protocol::wire::frame::FrameKind;
use rune::rune_json::Value;
use rune::{Key, Runtime};

use super::BUILT;
use crate::desk::Desk;
use crate::test_support::drive::{TICK, run_frames};
use crate::test_support::terminal::Replica;
use crate::test_support::{SCALE, SIZE};

/// The app's window on one terminal showing `output`, and its server.
fn window(output: &str) -> (Replica, Runtime<Desk>) {
    let mut replica = Replica::new(80, 24, 1);
    replica.feed(output);
    let mut desk = crate::test_support::window();
    replica.show(&mut desk);
    let mut rt = crate::test_support::app(desk, SIZE, SCALE);
    rt.on_key = Some(Desk::key);
    rt.poll = Some(|d, _, tx| d.follow_reader(tx));
    run_frames(&mut rt, 2);
    (replica, rt)
}

/// Feed `output` and draw it.
fn show(replica: &mut Replica, rt: &mut Runtime<Desk>, output: &str) {
    replica.feed(output);
    rt.update(|_, _| {});
    rt.frame(TICK);
}

fn built() -> u64 {
    BUILT.with(std::cell::Cell::get)
}

/// Every node of `tree` whose role is `role`, depth first.
fn with_role<'a>(tree: &'a Value, role: &str, found: &mut Vec<&'a Value>) {
    if tree["role"] == role {
        found.push(tree);
    }
    for child in tree["children"].as_array().into_iter().flatten() {
        with_role(child, role, found);
    }
}

fn terminal(rt: &Runtime<Desk>) -> Value {
    let tree = rt.accessibility_json();
    let mut found = Vec::new();
    with_role(&tree, "terminal", &mut found);
    assert_eq!(found.len(), 1, "one terminal: {tree}");
    found[0].clone()
}

#[test]
fn without_a_reader_the_screen_is_never_flattened() {
    let (mut replica, mut rt) = window("$ ");
    let before = built();
    for n in 0..100 {
        show(&mut replica, &mut rt, &format!("line {n}\r\n"));
    }
    assert_eq!(built(), before, "no screen built for nobody");
    let node = terminal(&rt);
    assert!(node.get("value").is_none(), "{node}");
    assert!(
        node["name"].as_str().is_some_and(|n| !n.is_empty()),
        "named: {node}"
    );
}

#[test]
fn a_reader_arriving_builds_the_screen_once_and_hears_what_changes() {
    let (mut replica, mut rt) = window("\x1b[2J\x1b[Hhello\r\n$ ");
    let before = built();
    rt.update(|d, _| {
        d.set_assistive_reader(true);
    });
    run_frames(&mut rt, 3);
    assert_eq!(built(), before + 1, "the reader's arrival rebuilds once");
    let node = terminal(&rt);
    assert_eq!(node["value"], "hello\n$", "{node}");
    assert!(node["states"].to_string().contains("read-only"), "{node}");
    show(&mut replica, &mut rt, "ls\r\n");
    assert_eq!(terminal(&rt)["value"], "hello\n$ ls");
}

#[test]
fn typing_still_reaches_the_terminal_while_a_reader_reads() {
    let (_replica, mut rt) = window("$ ");
    rt.update(|d, _| {
        d.set_assistive_reader(true);
    });
    run_frames(&mut rt, 3);
    let client = rt.state.connection.client.clone().expect("a client");
    let _ = client.take_outbound();
    rt.key(crate::keys::plain(Key::Text("a".into())));
    run_frames(&mut rt, 2);
    let keys = (client.take_outbound().iter())
        .filter(|bytes| {
            matches!(
                FrameKind::decode(bytes).expect("a frame").0,
                FrameKind::InputKey { .. }
            )
        })
        .count();
    assert_eq!(keys, 1, "the key reaches the terminal");
    let mut focused = None;
    rt.update(|_, tx| focused = tx.focused().map(str::to_owned));
    assert_eq!(focused, None, "the terminal keeps the keyboard");
}
