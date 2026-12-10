//! Zoom belongs to a tab: leaving a tab keeps its zoom for the way back,
//! and each tab's zoom is its own (#2966).

use phux_client_core::layout::{ArrangementDoc, Group, LayoutNode, LayoutState, SplitDir};
use phux_protocol::ids::ResourceId;
use rune::Runtime;

use crate::desk::Desk;
use crate::keys::Shortcut;
use crate::test_support::drive::settle_springs;
use crate::test_support::live;
use crate::test_support::scene::Scene;

fn id(n: u32) -> ResourceId {
    ResourceId::local(n)
}

/// Tab 1 splits terminals 1 and 2; tab 2 holds terminal 3. Tab 1 shows.
fn window() -> Runtime<Desk> {
    let tree = |tree| LayoutState {
        tree: Some(tree),
        ..LayoutState::default()
    };
    let split = LayoutNode::Split {
        dir: SplitDir::Horizontal,
        ratio: 0.5,
        left: Box::new(LayoutNode::Leaf(id(1))),
        right: Box::new(LayoutNode::Leaf(id(2))),
    };
    let groups = vec![
        Group::with_id([1; 16], "1".to_owned(), tree(split)),
        Group::with_id([2; 16], "2".to_owned(), tree(LayoutNode::Leaf(id(3)))),
    ];
    let scene = Scene::organized_over(3, str::to_owned);
    let doc = ArrangementDoc::from_groups(groups);
    crate::test_support::arranged::arrange(&scene.replica.client, 3, &doc);
    let env = rune::Env::new(true, crate::test_support::SCALE);
    let mut rt = live::live(scene.desk, (1100.0, 720.0), env);
    rt.update(Scene::arrive(scene.topology, scene.agents));
    rt.update(|d, _| d.relayout());
    settle_springs(&mut rt);
    rt
}

fn shown(rt: &Runtime<Desk>) -> Option<ResourceId> {
    rt.state.shown_resource().cloned()
}

/// Move with `how`, and lay out once the switch has landed, as the poll
/// does when the server's news comes.
fn go(rt: &mut Runtime<Desk>, how: impl FnOnce(&mut Runtime<Desk>)) {
    how(rt);
    settle_springs(rt);
    rt.update(|d, _| d.relayout());
    settle_springs(rt);
}

fn zoomed_on(rt: &Runtime<Desk>) -> Option<ResourceId> {
    match (&rt.state.connection.zoomed, &rt.state.connection.layout) {
        (Some(zoomed), Some(LayoutNode::Leaf(alone))) if zoomed == alone => Some(alone.clone()),
        _ => None,
    }
}

/// A way to the tab at an index.
type Way = fn(&mut Runtime<Desk>, usize);

fn by_key(rt: &mut Runtime<Desk>, to: usize) {
    let step = if to == 1 {
        Shortcut::NextTab
    } else {
        Shortcut::PreviousTab
    };
    live::press(rt, step);
}

fn by_click(rt: &mut Runtime<Desk>, to: usize) {
    rt.update(|d, _| d.click_tab(to));
}

fn by_row(rt: &mut Runtime<Desk>, to: usize) {
    rt.update(|d, _| d.select_tab(to));
}

#[test]
fn a_tab_keeps_its_zoom_while_another_shows() {
    let mut rt = window();
    assert_eq!(shown(&rt), Some(id(1)));
    rt.update(|d, _| d.toggle_zoom());
    assert_eq!(zoomed_on(&rt), Some(id(1)));
    // By key, by click and by the palette's row, and back.
    let ways: [Way; 3] = [by_key, by_click, by_row];
    for way in ways {
        go(&mut rt, |rt| way(rt, 1));
        assert_eq!(shown(&rt), Some(id(3)));
        assert!(rt.state.connection.zoomed.is_none(), "tab 2 is not zoomed");
        go(&mut rt, |rt| way(rt, 0));
        assert_eq!(shown(&rt), Some(id(1)));
        assert_eq!(zoomed_on(&rt), Some(id(1)), "tab 1 is zoomed again");
    }
}

#[test]
fn each_tab_zooms_on_its_own() {
    let mut rt = window();
    rt.update(|d, _| d.toggle_zoom());
    go(&mut rt, |rt| live::press(rt, Shortcut::NextTab));
    // Zooming and unzooming tab 2 leaves tab 1's zoom alone.
    rt.update(|d, _| d.toggle_zoom());
    assert_eq!(zoomed_on(&rt), Some(id(3)));
    rt.update(|d, _| d.toggle_zoom());
    assert!(rt.state.connection.zoomed.is_none());
    rt.update(|d, _| d.toggle_zoom());
    go(&mut rt, |rt| live::press(rt, Shortcut::PreviousTab));
    assert_eq!(zoomed_on(&rt), Some(id(1)));
    go(&mut rt, |rt| live::press(rt, Shortcut::NextTab));
    assert_eq!(zoomed_on(&rt), Some(id(3)));
    // Unzooming tab 2 here does not reach tab 1.
    rt.update(|d, _| d.toggle_zoom());
    go(&mut rt, |rt| live::press(rt, Shortcut::PreviousTab));
    assert_eq!(zoomed_on(&rt), Some(id(1)));
}
