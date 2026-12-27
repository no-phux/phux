//! Zoom belongs to a tab: leaving a tab keeps its zoom for the way back,
//! each tab's zoom is its own, and stale targets, closes, splits, and
//! reconnects stay safe (#2966).

use phux_client_core::layout::{ArrangementDoc, Group, LayoutNode, LayoutState, SplitDir};
use phux_protocol::ids::ResourceId;
use rune::Runtime;

use crate::desk::Desk;
use crate::test_support::drive::TICK;
use crate::test_support::live;
use crate::test_support::scene::Scene;

fn id(n: u32) -> ResourceId {
    ResourceId::local(n)
}

fn group(n: u8, name: &str, tree: LayoutNode) -> Group {
    Group::with_id(
        [n; 16],
        name.to_owned(),
        LayoutState {
            tree: Some(tree),
            ..LayoutState::default()
        },
    )
}

fn split(left: u32, right: u32) -> LayoutNode {
    LayoutNode::Split {
        dir: SplitDir::Horizontal,
        ratio: 0.5,
        left: Box::new(LayoutNode::Leaf(id(left))),
        right: Box::new(LayoutNode::Leaf(id(right))),
    }
}

/// Tab 1 splits terminals 1 and 2; tab 2 holds terminal 3. Tab 1 shows.
fn window() -> Runtime<Desk> {
    window_with(
        3,
        vec![
            group(1, "1", split(1, 2)),
            group(2, "2", LayoutNode::Leaf(id(3))),
        ],
    )
}

fn window_with(terminals: u32, groups: Vec<Group>) -> Runtime<Desk> {
    let mut scene = Scene::organized_over(terminals, str::to_owned);
    for pane in &mut scene.topology.panes {
        if pane.terminal_id.local_id().is_some_and(|n| n <= terminals) {
            pane.session_id = 1;
            pane.session_name = "phux".to_owned();
        }
    }
    let doc = ArrangementDoc::from_groups(groups);
    crate::test_support::arranged::arrange(&scene.replica.client, terminals, &doc);
    let env = rune::Env::new(true, crate::test_support::SCALE);
    let mut rt = live::live(scene.desk, (1100.0, 720.0), env);
    rt.update(Scene::arrive(scene.topology, scene.agents));
    rt.update(|d, _| {
        d.connection.view_server = Some(vec![1; 16]);
        d.relayout();
    });
    settle_springs(&mut rt);
    rt
}

fn shown(rt: &Runtime<Desk>) -> Option<ResourceId> {
    rt.state.shown_resource().cloned()
}

/// Keep all 90 polls and layout passes at 60 Hz. Only the settled frame
/// needs paint instances for the next assertion or interaction.
fn settle_springs(rt: &mut Runtime<Desk>) {
    for _ in 1..90 {
        rt.step_headless(TICK);
    }
    rt.frame(TICK);
}

mod native;

/// Move with `how`, and lay out once the switch has landed, as the poll
/// does when the server's news comes.
fn go(rt: &mut Runtime<Desk>, how: impl FnOnce(&mut Runtime<Desk>)) {
    how(rt);
    settle_springs(rt);
    rt.update(|d, _| d.relayout());
    settle_springs(rt);
}
