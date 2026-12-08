//! The grid's words for a screen reader: none without one, and with one a
//! text area whose caret follows the terminal cursor.

use phux_protocol::wire::frame::FrameKind;
use rune::{Key, Runtime};
use serde_json::Value;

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

/// The node keyed `key`, depth first.
fn keyed<'a>(tree: &'a Value, key: &str) -> Option<&'a Value> {
    if tree["key"] == key {
        return Some(tree);
    }
    tree["children"]
        .as_array()?
        .iter()
        .find_map(|child| keyed(child, key))
}

/// The text area a reader navigates for the shown terminal.
fn area(rt: &Runtime<Desk>) -> Value {
    let key = super::reader_key(rt.state.shown_resource().expect("shown"));
    let tree = rt.accessibility_json();
    keyed(&tree, &key)
        .unwrap_or_else(|| panic!("no {key}: {tree}"))
        .clone()
}

/// What the shown terminal's card calls it.
fn card_name(rt: &Runtime<Desk>) -> Value {
    let key = crate::ui::element_keys::pane_card(rt.state.shown_resource().expect("shown"));
    let tree = rt.accessibility_json();
    keyed(&tree, &key).expect("the card")["name"].clone()
}

/// The vertical bounds of the text area's lines, in points.
fn line_tops(rt: &Runtime<Desk>) -> Vec<f64> {
    use rune::accesskit::Role;
    let tree = rt.accessibility_tree();
    let key = super::reader_key(rt.state.shown_resource().expect("shown"));
    let (_, field) = (tree.nodes.iter())
        .find(|(_, n)| n.author_id() == Some(key.as_str()))
        .expect("the text area");
    field
        .children()
        .iter()
        .filter_map(|id| tree.nodes.iter().find(|(n, _)| n == id))
        .filter(|(_, n)| n.role() == Role::TextRun)
        .filter_map(|(_, n)| n.bounds().map(|b| b.y0))
        .collect()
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
fn a_reader_arriving_builds_the_screen_once_with_its_caret_at_the_cursor() {
    let (mut replica, mut rt) = window("\x1b[2J\x1b[Hhello\r\n$ ");
    let before = built();
    rt.update(|d, _| {
        d.set_assistive_reader(true);
    });
    run_frames(&mut rt, 3);
    assert_eq!(built(), before + 1, "the reader's arrival rebuilds once");
    let tree = rt.accessibility_json();
    let mut terminals = Vec::new();
    with_role(&tree, "terminal", &mut terminals);
    assert!(
        terminals.is_empty(),
        "the text area stands for the terminal"
    );
    let node = area(&rt);
    assert_eq!(node["value"], "hello\n$ ", "{node}");
    assert_eq!(node["roleDescription"], "terminal", "{node}");
    assert_eq!(node["name"], card_name(&rt), "named by its pane");
    assert!(node["states"].to_string().contains("read-only"), "{node}");
    // `[line, char, line, char]`: collapsed on the second line after `$ `.
    let selection = node["selection"].as_array().expect("a caret").clone();
    assert_eq!(selection[0], selection[2], "collapsed: {node}");
    assert_eq!(
        (&selection[1], &selection[3]),
        (&Value::from(2), &Value::from(2))
    );
    let tops = line_tops(&rt);
    assert_eq!(tops.len(), 2, "a line per row: {tops:?}");
    let cell_h = f64::from(rt.state.metrics().cell_h);
    for (row, y) in tops.iter().enumerate() {
        let want = tops[0] + row as f64 * cell_h;
        assert!((y - want).abs() <= 1.0, "row {row} at {y}, not {want}");
    }
    show(&mut replica, &mut rt, "\x1b[3;5H");
    let moved = area(&rt);
    assert_ne!(
        moved["selection"], node["selection"],
        "the caret follows the cursor"
    );
    let value = moved["value"].as_str().expect("a value");
    assert_eq!(value, "hello\n$\n    ", "the cursor's row is padded to it");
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
    assert_eq!(focused, None, "the text area never takes the keyboard");
}

#[test]
fn a_drag_over_the_text_area_selects_in_the_terminal() {
    for reading in [false, true] {
        let (_replica, mut rt) = window(&"selected words here\r\n".repeat(4));
        rt.update(|d, _| {
            d.set_assistive_reader(reading);
        });
        run_frames(&mut rt, 3);
        let terminal = rt.state.shown_resource().expect("shown").clone();
        let key = super::reader_key(&terminal);
        let rect = crate::ui::element(&rt, &format!("grid-{terminal}")).rect;
        let (x, y) = (rect[0] + 4.0, rect[1] + 4.0);
        rt.pointer_down(x, y);
        rt.pointer_move(x + 120.0, y + 20.0);
        rt.frame(0.0);
        rt.pointer_up(x + 120.0, y + 20.0);
        run_frames(&mut rt, 2);
        let mut focused = None;
        rt.update(|_, tx| focused = tx.focused().map(str::to_owned));
        assert_ne!(
            focused.as_deref(),
            Some(key.as_str()),
            "the drag never focuses it"
        );
        let client = rt.state.connection.client.clone().expect("a client");
        let view = rt.state.view_of(&terminal).expect("a view");
        let selected = client
            .engine()
            .expect("an engine")
            .view_selection_text(view);
        let selected = String::from_utf8(selected.expect("a selection")).expect("text");
        assert!(
            !selected.is_empty(),
            "reading={reading}: the terminal selected nothing"
        );
    }
}
