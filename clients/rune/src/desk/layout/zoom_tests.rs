//! Zoom belongs to a tab: leaving a tab keeps its zoom for the way back,
//! each tab's zoom is its own, and stale targets, closes, splits, and
//! reconnects stay safe (#2966).

use phux_client_core::layout::{ArrangementDoc, Group, LayoutNode, LayoutState, SplitDir, leaves};
use phux_config_core::rune::TabBar;
use phux_protocol::ids::ResourceId;
use rune::Runtime;

use crate::desk::Desk;
use crate::keys::Shortcut;
use crate::palette::Target;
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
    scene.desk.settings.tab_bar = TabBar::Top;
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

#[cfg(feature = "opencode-view")]
mod native;

/// Move with `how`, and lay out once the switch has landed, as the poll
/// does when the server's news comes.
fn go(rt: &mut Runtime<Desk>, how: impl FnOnce(&mut Runtime<Desk>)) {
    how(rt);
    settle_springs(rt);
    rt.update(|d, _| d.relayout());
    settle_springs(rt);
}

#[test]
fn edge_scroll_drop_writes_the_tab_that_came_into_view() {
    use crate::test_support::drive::run_frames;
    let groups = (1..=7_u8)
        .map(|n| group(n, "A long tab name", LayoutNode::Leaf(id(n.into()))))
        .collect();
    let mut rt = window_with(7, groups);
    rt.set_viewport((640.0, 400.0), crate::test_support::SCALE);
    rt.update(|d, _| d.set_sidebar_open(false));
    settle_springs(&mut rt);
    let [x, _, width, _] = rt.presented(Desk::TAB_STRIP).unwrap().0;
    let (start, y) = rt.find("tab-0").unwrap();
    let edge = x + width - 6.0;
    assert!(rt.presented("tab-6").unwrap().0[0] > edge);
    rt.pointer_down(start, y);
    rt.pointer_move(edge, y);
    run_frames(&mut rt, 150);
    assert_eq!(
        rt.state.connection.reorder.target(),
        Some(crate::desk::Grab::Tab([7; 16]))
    );
    rt.pointer_up(edge, y);
    run_frames(&mut rt, 2);
    let order: Vec<_> = rt
        .state
        .connection
        .tabs
        .list
        .iter()
        .map(|tab| tab.id[0])
        .collect();
    assert_eq!(order, [2, 3, 4, 5, 6, 7, 1]);
}

fn zoomed_on(rt: &Runtime<Desk>) -> Option<ResourceId> {
    match (&rt.state.connection.zoomed, &rt.state.connection.layout) {
        (Some(zoomed), Some(LayoutNode::Leaf(alone))) if zoomed == alone => Some(alone.clone()),
        _ => None,
    }
}

/// A way to the tab at an index.
type Way = fn(&mut Runtime<Desk>, usize);

/// Press `action`'s chord and flush the input frame (without calling `relayout`).
fn press(rt: &mut Runtime<Desk>, action: Shortcut) {
    live::press(rt, action);
    rt.frame(0.0);
}

fn by_step_key(rt: &mut Runtime<Desk>, to: usize) {
    let step = if to == 1 {
        Shortcut::NextTab
    } else {
        Shortcut::PreviousTab
    };
    press(rt, step);
}

fn by_tab_key(rt: &mut Runtime<Desk>, to: usize) {
    let index = u8::try_from(to).expect("small tab index");
    press(rt, Shortcut::Tab(index));
}

fn by_tab_click(rt: &mut Runtime<Desk>, to: usize) {
    let key = format!("tab-{to}");
    let ([x, y, w, h], _) = rt.presented(&key).expect("rendered tab strip button");
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    rt.pointer_down(cx, cy);
    rt.pointer_up(cx, cy);
    rt.frame(0.0);
}

fn by_palette_target(rt: &mut Runtime<Desk>, target: &Target) {
    press(rt, Shortcut::Palette);
    assert!(rt.state.palette_open, "palette opened");
    let found = rt
        .state
        .palette_hits()
        .into_iter()
        .find(|hit| hit.item.target == *target)
        .unwrap_or_else(|| panic!("palette hit for {target:?}"));
    rt.update(|d, tx| {
        d.palette_query.replace_text(&found.item.title);
        d.palette_edited();
        d.palette_run_target(found.item.target, tx);
    });
    assert!(!rt.state.palette_open, "palette closed");
}

fn by_palette_tab(rt: &mut Runtime<Desk>, to: usize) {
    let pane = rt.state.connection.tabs.list[to].resources[0].clone();
    let session = rt
        .state
        .selected_session_name()
        .expect("selected session name");
    by_palette_target(rt, &Target::Terminal { id: pane, session });
}

fn by_palette_action(rt: &mut Runtime<Desk>, to: usize) {
    let action = if to == 1 {
        Shortcut::NextTab
    } else {
        Shortcut::PreviousTab
    };
    by_palette_target(rt, &Target::Action(action));
}

#[test]
fn a_tab_keeps_its_zoom_across_key_click_and_palette_navigation() {
    let mut rt = window();
    assert_eq!(shown(&rt), Some(id(1)));
    press(&mut rt, Shortcut::ZoomPane);
    settle_springs(&mut rt);
    assert_eq!(zoomed_on(&rt), Some(id(1)));

    let ways: [Way; 5] = [
        by_step_key,
        by_tab_key,
        by_tab_click,
        by_palette_tab,
        by_palette_action,
    ];
    for way in ways {
        go(&mut rt, |rt| way(rt, 1));
        assert_eq!(shown(&rt), Some(id(3)));
        assert!(rt.state.connection.zoomed.is_none(), "tab 2 is not zoomed");
        go(&mut rt, |rt| way(rt, 0));
        assert_eq!(shown(&rt), Some(id(1)));
        assert_eq!(zoomed_on(&rt), Some(id(1)), "tab 1 is zoomed again");
    }

    // LastTab bounces back and forth without dropping tab 1's zoom.
    go(&mut rt, |rt| {
        by_palette_target(rt, &Target::Action(Shortcut::LastTab));
    });
    assert_eq!(shown(&rt), Some(id(3)));
    assert!(rt.state.connection.zoomed.is_none());
    go(&mut rt, |rt| {
        by_palette_target(rt, &Target::Action(Shortcut::LastTab));
    });
    assert_eq!(shown(&rt), Some(id(1)));
    assert_eq!(zoomed_on(&rt), Some(id(1)));
}

#[test]
fn each_tab_zooms_on_its_own_including_before_relayout() {
    let mut rt = window();
    press(&mut rt, Shortcut::ZoomPane);
    assert_eq!(zoomed_on(&rt), Some(id(1)));

    // Pressing ZoomPane right after NextTab, before poll relayouts, must zoom
    // tab 2 rather than clobbering tab 1's zoom.
    press(&mut rt, Shortcut::NextTab);
    press(&mut rt, Shortcut::ZoomPane);
    settle_springs(&mut rt);
    assert_eq!(shown(&rt), Some(id(3)));
    assert_eq!(zoomed_on(&rt), Some(id(3)));

    // Unzooming and re-zooming tab 2 leaves tab 1's zoom alone.
    press(&mut rt, Shortcut::ZoomPane);
    assert!(rt.state.connection.zoomed.is_none());
    press(&mut rt, Shortcut::ZoomPane);
    assert_eq!(zoomed_on(&rt), Some(id(3)));

    go(&mut rt, |rt| press(rt, Shortcut::PreviousTab));
    assert_eq!(zoomed_on(&rt), Some(id(1)));
    go(&mut rt, |rt| press(rt, Shortcut::NextTab));
    assert_eq!(zoomed_on(&rt), Some(id(3)));

    // Unzooming tab 2 here does not reach tab 1.
    press(&mut rt, Shortcut::ZoomPane);
    go(&mut rt, |rt| press(rt, Shortcut::PreviousTab));
    assert_eq!(zoomed_on(&rt), Some(id(1)));
}

#[test]
fn jumping_to_another_pane_in_a_zoomed_tab_unzooms_cleanly() {
    let mut rt = window();
    let session = rt.state.selected_session_name().expect("session");
    press(&mut rt, Shortcut::ZoomPane);
    assert_eq!(zoomed_on(&rt), Some(id(1)));

    // Picking sibling pane 2 from the palette while zoomed on pane 1 unzooms
    // tab 1 and renders both panes without leaving layout stale.
    go(&mut rt, |rt| {
        by_palette_target(
            rt,
            &Target::Terminal {
                id: id(2),
                session: session.clone(),
            },
        );
    });
    assert_eq!(shown(&rt), Some(id(2)));
    assert!(rt.state.connection.zoomed.is_none());
    assert!(rt.state.connection.tabs.zoom_kept.is_empty());
    assert!(!rt.state.layout_is_stale());
    assert_eq!(
        leaves(rt.state.connection.layout.as_ref().expect("layout")),
        vec![id(1), id(2)]
    );

    // Zooming pane 2, switching to tab 2, then returning directly to pane 1
    // drops tab 1's zoom on pane 2.
    press(&mut rt, Shortcut::ZoomPane);
    assert_eq!(zoomed_on(&rt), Some(id(2)));
    go(&mut rt, |rt| by_step_key(rt, 1));
    assert!(rt.state.connection.zoomed.is_none());
    go(&mut rt, |rt| {
        by_palette_target(rt, &Target::Terminal { id: id(1), session });
    });
    assert_eq!(shown(&rt), Some(id(1)));
    assert!(rt.state.connection.zoomed.is_none());
    assert!(rt.state.connection.tabs.zoom_kept.is_empty());
}

#[test]
fn cycle_in_session_unzooms_within_tab_and_preserves_zoom_across_tabs() {
    let mut rt = window();
    // Zoom pane 2 (last pane of tab 1), then cycle forward into tab 2.
    go(&mut rt, |rt| rt.update(|d, _| d.focus_pane(&id(2))));
    press(&mut rt, Shortcut::ZoomPane);
    assert_eq!(zoomed_on(&rt), Some(id(2)));

    go(&mut rt, |rt| rt.update(|d, _| d.cycle_in_session(1)));
    assert_eq!(shown(&rt), Some(id(3)));
    assert!(rt.state.connection.zoomed.is_none());

    // Returning to tab 1 restores zoom on pane 2.
    go(&mut rt, |rt| by_step_key(rt, 0));
    assert_eq!(zoomed_on(&rt), Some(id(2)));

    // Cycling backward inside tab 1 to pane 1 unzooms tab 1.
    go(&mut rt, |rt| rt.update(|d, _| d.cycle_in_session(-1)));
    assert_eq!(shown(&rt), Some(id(1)));
    assert!(rt.state.connection.zoomed.is_none());
    assert!(rt.state.connection.tabs.zoom_kept.is_empty());
}

#[test]
fn opening_a_new_tab_keeps_the_original_tabs_zoom() {
    let mut rt = window_with(
        4,
        vec![
            group(1, "1", split(1, 2)),
            group(2, "2", LayoutNode::Leaf(id(3))),
        ],
    );
    press(&mut rt, Shortcut::ZoomPane);
    assert_eq!(zoomed_on(&rt), Some(id(1)));

    // Asking for a new tab does not clear tab 1's zoom while spawning.
    press(&mut rt, Shortcut::NewTerminal);
    assert_eq!(zoomed_on(&rt), Some(id(1)));

    // Once the server places terminal 4 in a new tab and we show it, tab 3 is
    // unzoomed and returning to tab 1 restores tab 1's zoom.
    let client = rt.state.connection.client.clone().expect("client");
    let doc = ArrangementDoc::from_groups(vec![
        group(1, "1", split(1, 2)),
        group(2, "2", LayoutNode::Leaf(id(3))),
        group(3, "3", LayoutNode::Leaf(id(4))),
    ]);
    crate::test_support::arranged::arrange(&client, 4, &doc);
    let session = rt.state.selected_session_name().expect("session");
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(4), &session)));
    assert_eq!(shown(&rt), Some(id(4)));
    assert!(rt.state.connection.zoomed.is_none());

    go(&mut rt, |rt| by_tab_click(rt, 0));
    assert_eq!(shown(&rt), Some(id(1)));
    assert_eq!(zoomed_on(&rt), Some(id(1)));
}

#[test]
fn splitting_a_zoomed_tab_unzooms_only_that_tab() {
    let mut rt = window_with(
        4,
        vec![group(1, "1", split(1, 2)), group(2, "2", split(3, 4))],
    );
    // Zoom both tabs independently.
    press(&mut rt, Shortcut::ZoomPane);
    assert_eq!(zoomed_on(&rt), Some(id(1)));
    go(&mut rt, |rt| by_step_key(rt, 1));
    press(&mut rt, Shortcut::ZoomPane);
    assert_eq!(zoomed_on(&rt), Some(id(3)));
    go(&mut rt, |rt| by_step_key(rt, 0));
    assert_eq!(zoomed_on(&rt), Some(id(1)));

    // Splitting tab 1 unzooms tab 1 immediately and leaves tab 2's zoom kept.
    press(&mut rt, Shortcut::SplitRight);
    rt.update(|d, _| d.relayout());
    assert!(rt.state.connection.zoomed.is_none());
    assert_eq!(
        leaves(rt.state.connection.layout.as_ref().expect("layout")),
        vec![id(1), id(2)]
    );

    // Tab 2 is still zoomed when we switch to it; tab 1 stays unzoomed back.
    go(&mut rt, |rt| by_step_key(rt, 1));
    assert_eq!(zoomed_on(&rt), Some(id(3)));
    go(&mut rt, |rt| by_step_key(rt, 0));
    assert!(rt.state.connection.zoomed.is_none());
}

#[test]
fn closing_a_zoomed_pane_or_tab_ends_its_zoom_without_affecting_other_tabs() {
    let mut rt = window_with(
        4,
        vec![group(1, "1", split(1, 2)), group(2, "2", split(3, 4))],
    );
    // Zoom tab 1 on pane 1 and tab 2 on pane 3.
    press(&mut rt, Shortcut::ZoomPane);
    go(&mut rt, |rt| by_step_key(rt, 1));
    press(&mut rt, Shortcut::ZoomPane);
    go(&mut rt, |rt| by_step_key(rt, 0));
    assert_eq!(zoomed_on(&rt), Some(id(1)));

    // Pane 1 closes: its zoom ends and does not linger in zoom_kept.
    let session = rt.state.selected_session_name().expect("session");
    go(&mut rt, |rt| {
        rt.update(|d, _| {
            d.drop_leaf(&id(1));
            if let Some(topology) = d.connection.topology.as_mut() {
                topology.panes.retain(|pane| pane.terminal_id != id(1));
            }
            d.show(&id(2), &session);
        });
    });
    assert_eq!(shown(&rt), Some(id(2)));
    assert!(rt.state.connection.zoomed.is_none());
    assert!(
        !rt.state.connection.tabs.zoom_kept.contains(&id(1)),
        "closed pane must not linger in zoom_kept"
    );

    // Tab 2's zoom survived tab 1's pane close.
    go(&mut rt, |rt| by_step_key(rt, 1));
    assert_eq!(zoomed_on(&rt), Some(id(3)));
}

#[test]
fn closing_and_reopening_a_zoomed_tab_clears_its_zoom_and_keeps_others() {
    let mut rt = window_with(
        4,
        vec![group(1, "1", split(1, 2)), group(2, "2", split(3, 4))],
    );
    // Zoom tab 1 and tab 2.
    press(&mut rt, Shortcut::ZoomPane);
    go(&mut rt, |rt| by_step_key(rt, 1));
    press(&mut rt, Shortcut::ZoomPane);
    go(&mut rt, |rt| by_step_key(rt, 0));
    assert_eq!(zoomed_on(&rt), Some(id(1)));

    // Close tab 1 through undo-close grace (terminals remain listed in topology).
    go(&mut rt, |rt| {
        rt.update(|d, _| {
            assert!(d.retire_terminals(vec![id(1), id(2)]));
        });
    });
    // Tab 2 becomes shown and keeps its zoom; tab 1's zoom is gone.
    assert!(
        !rt.state.connection.tabs.zoom_kept.contains(&id(1)),
        "closed tab's zoomed pane is forgotten even while listed in grace"
    );
    let session = rt.state.selected_session_name().expect("session");
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(3), &session)));
    assert_eq!(zoomed_on(&rt), Some(id(3)));

    // Reopening tab 1 while tab 2 is zoomed leaves tab 1 unzoomed and keeps
    // tab 2's zoom intact.
    go(&mut rt, |rt| rt.update(|d, _| d.reopen_closed_tab()));
    assert_eq!(shown(&rt), Some(id(1)));
    assert!(rt.state.connection.zoomed.is_none());
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(3), &session)));
    assert_eq!(zoomed_on(&rt), Some(id(3)));
}

#[test]
fn stale_targets_plugin_zoom_and_reconnect_incarnations_are_safe() {
    let mut rt = window();
    press(&mut rt, Shortcut::ZoomPane);
    assert_eq!(zoomed_on(&rt), Some(id(1)));

    // A plugin requesting zoom on another pane must not overwrite tab 1's zoom.
    rt.update(|d, _| d.request_zoom(id(3)));
    assert_eq!(zoomed_on(&rt), Some(id(1)));
    // An unlisted stale target in zoom_kept is pruned on relayout.
    rt.update(|d, _| {
        d.connection.tabs.zoom_kept.push(id(99));
        d.relayout();
    });
    assert!(!rt.state.connection.tabs.zoom_kept.contains(&id(99)));
    assert!(rt.state.connection.tabs.zoom_kept.contains(&id(3)));

    // Switching to tab 2 activates the requested zoom on pane 3 while keeping tab 1.
    go(&mut rt, |rt| by_step_key(rt, 1));
    assert_eq!(zoomed_on(&rt), Some(id(3)));

    // Reconnect on the same server incarnation preserves zoom on live panes.
    let client = rt.state.connection.client.clone().expect("client");
    rt.update(|d, _| {
        d.reopen_after_reconnect(&client);
        d.relayout();
    });
    assert_eq!(zoomed_on(&rt), Some(id(3)));
    go(&mut rt, |rt| by_step_key(rt, 0));
    assert_eq!(zoomed_on(&rt), Some(id(1)));

    // Reconnect to a new server incarnation drops stale zoom even when numeric
    // terminal ids repeat.
    go(&mut rt, |rt| by_step_key(rt, 1));
    assert_eq!(zoomed_on(&rt), Some(id(3)));
    rt.update(|d, _| {
        d.connection.view_server = Some(vec![2; 16]);
        d.relayout();
    });
    assert!(rt.state.connection.zoomed.is_none());
    assert!(rt.state.connection.tabs.zoom_kept.is_empty());
    go(&mut rt, |rt| by_step_key(rt, 0));
    assert!(rt.state.connection.zoomed.is_none());

    // Connection replacement starts with clean zoom state.
    let next = rt.state.connection.successor();
    assert!(next.zoomed.is_none());
    assert!(next.tabs.zoom_kept.is_empty());
    assert!(next.tabs.zoom_server.is_none());
}
