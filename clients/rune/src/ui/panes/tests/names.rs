//! Each pane's name, as a screen reader hears it: told apart by title,
//! state and place, never four times "Terminal".

use rune::Runtime;
use serde_json::Value;

use crate::desk::Desk;
use crate::test_support::drive::run_frames;
use crate::test_support::scene::Scene;
use crate::test_support::server::agent;
use crate::test_support::{GALLERY, SCALE};

/// The gallery's split: two terminals side by side, the first focused,
/// with an agent in the second asking for you when `asking`.
fn split(asking: bool) -> Runtime<Desk> {
    let scene = Scene::new(str::to_owned, true);
    let mut rt = crate::test_support::app(scene.desk, GALLERY, SCALE);
    rt.frame(0.0);
    let mut agents = scene.agents;
    if asking {
        agents.push(agent(2, "codex", "blocked"));
    }
    rt.update(Scene::arrive(scene.topology, agents));
    run_frames(&mut rt, 3);
    rt
}

/// The names of every node in `tree` whose role is `role`.
fn names(tree: &Value, role: &str, found: &mut Vec<String>) {
    if tree["role"] == role {
        found.push(tree["name"].as_str().unwrap_or_default().to_owned());
    }
    for child in tree["children"].as_array().into_iter().flatten() {
        names(child, role, found);
    }
}

fn terminals(rt: &Runtime<Desk>) -> Vec<String> {
    let mut found = Vec::new();
    names(&rt.accessibility_json(), "terminal", &mut found);
    found
}

#[test]
fn each_terminal_is_named_by_its_title_state_and_place() {
    let rt = split(true);
    let named = terminals(&rt);
    assert_eq!(named.len(), 2, "{named:?}");
    assert_ne!(named[0], named[1], "told apart");
    assert!(named[0].ends_with(", pane 1 of 2"), "{named:?}");
    assert!(named[1].ends_with(", pane 2 of 2"), "{named:?}");
    assert!(
        named[1].contains("needs you"),
        "the asking agent says so: {named:?}"
    );
    assert!(
        named.iter().all(|n| !n.starts_with("Terminal")),
        "{named:?}"
    );
    let card = crate::ui::element_keys::pane_card(rt.state.shown_resource().expect("shown"));
    let tree = rt.accessibility_json();
    let node = crate::ui::keyed(&tree, &card).expect("the focused pane's card");
    assert_eq!(
        node["current"], "true",
        "the focused pane is the current one: {node}"
    );
}

#[test]
fn a_title_that_changes_renames_the_pane_without_rebuilding_its_words() {
    let mut rt = split(false);
    rt.update(|d, _| {
        d.set_assistive_reader(true);
    });
    run_frames(&mut rt, 2);
    let built = crate::grid::reader_builds();
    let before = terminal_area_names(&rt);
    rt.update(|d, _| {
        let topology = d.connection.topology.as_mut().expect("a topology");
        let pane = (topology.panes.iter_mut())
            .find(|p| p.terminal_id == phux_protocol::ids::ResourceId::local(2))
            .expect("pane 2");
        pane.title = Some("renamed".to_owned());
        pane.name = Some("renamed".to_owned());
        topology.resources.clear();
        crate::test_support::server::terminal_resources(topology);
    });
    run_frames(&mut rt, 2);
    let after = terminal_area_names(&rt);
    assert_ne!(before, after, "the name follows the title");
    assert_eq!(
        crate::grid::reader_builds(),
        built,
        "the words were not rebuilt"
    );
}

/// The names of the reader's text areas: on a desktop they stand for the
/// terminals.
fn terminal_area_names(rt: &Runtime<Desk>) -> Vec<String> {
    fn walk(tree: &Value, found: &mut Vec<String>) {
        if tree["roleDescription"] == "terminal" {
            found.push(tree["name"].as_str().unwrap_or_default().to_owned());
        }
        for child in tree["children"].as_array().into_iter().flatten() {
            walk(child, found);
        }
    }
    let mut found = Vec::new();
    walk(&rt.accessibility_json(), &mut found);
    found
}
