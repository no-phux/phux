use phux_protocol::ResourceId;
use phux_protocol::input::mouse::MouseEvent;
use proptest::prelude::*;

use super::{
    Env, FrameKind, InputEvent, MouseAction, MouseButton, Position, Rect, SidebarEdge,
    SidebarReservation, content_rect, fx, mev, tid,
};
use crate::layout::{ArrangementDoc, Group, LayoutNode, LayoutState, SplitDir, split_at};
use crate::multi_pane::{RouteDecision, compute_layout_in, route_mouse_event};

#[derive(Debug)]
struct MouseScene {
    state: LayoutState,
    viewport: (u16, u16),
    bar: Option<Position>,
    sidebar: Option<SidebarReservation>,
}

impl MouseScene {
    fn content(&self) -> Rect {
        content_rect(self.viewport, self.bar, self.sidebar)
    }

    fn env(&self, zoomed: Option<ResourceId>) -> Env<'static> {
        let workspace =
            ArrangementDoc::from_groups(vec![Group::new("1".to_owned(), self.state.clone())]);
        let mut fixture = fx(workspace);
        fixture.viewport = self.viewport;
        fixture.bar = self.bar;
        fixture.sidebar = self.sidebar;
        fixture.zoomed = zoomed;
        let mut env = Env::new(fixture);
        env.focused.clone_from(&self.state.focus);
        env
    }
}

prop_compose! {
    fn mouse_scene()(
        viewport in (60_u16..100, 8_u16..32),
        bar in prop::option::of(prop_oneof![Just(Position::Top), Just(Position::Bottom)]),
        sidebar in prop::option::of((
            prop_oneof![Just(SidebarEdge::Left), Just(SidebarEdge::Right)],
            1_u16..21,
        )),
        horizontal_root in any::<bool>(),
        ratios in (0.05_f32..0.95, 0.05_f32..0.95),
        focus in 1_u32..=3,
    ) -> MouseScene {
        let (root, child) = if horizontal_root {
            (SplitDir::Horizontal, SplitDir::Vertical)
        } else {
            (SplitDir::Vertical, SplitDir::Horizontal)
        };
        let tree = split_at(&LayoutNode::Leaf(tid(1)), &tid(1), &tid(2), root, ratios.0)
            .expect("root split");
        let tree = split_at(&tree, &tid(2), &tid(3), child, ratios.1).expect("nested split");
        MouseScene {
            state: LayoutState { tree: Some(tree), focus: Some(tid(focus)) },
            viewport,
            bar,
            sidebar: sidebar.map(|(edge, width)| SidebarReservation { edge, width }),
        }
    }
}

fn mouse_press((x, y): (u16, u16)) -> MouseEvent {
    mev(
        MouseAction::Press,
        MouseButton::Left,
        f64::from(x),
        f64::from(y),
    )
}

fn input_mouse(target: &ResourceId, local: (u16, u16)) -> FrameKind {
    FrameKind::InputMouse {
        terminal_id: target.clone(),
        event: mouse_press(local),
    }
}

fn mouse_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("mouse dispatch test runtime")
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    /// 921f1d1da: outer cells must hit the inset pane or divider painted there.
    #[test]
    fn inset_mouse_routes_to_painted_rects_and_dividers(
        scene in mouse_scene(),
        offset in any::<(u16, u16)>(),
    ) {
        let content = scene.content();
        let painted = compute_layout_in(&scene.state, content, scene.viewport);
        let route = |at| route_mouse_event(&scene.state, content, scene.viewport, &mouse_press(at));
        let mut presses = Vec::new();
        let mut expected_frames = Vec::new();
        for id in 1..=3 {
            let target = tid(id);
            let r = painted.rects[&target];
            for local @ (dx, dy) in [
                (0, 0),
                (offset.0 % r.w, offset.1 % r.h),
                (r.w - 1, r.h - 1),
            ] {
                let at = (r.x + dx, r.y + dy);
                prop_assert_eq!(route(at), RouteDecision::Pane {
                    target: target.clone(),
                    pane_x: f64::from(dx),
                    pane_y: f64::from(dy),
                    focus_changed: scene.state.focus.as_ref() != Some(&target),
                }, "cell {:?}", at);
                presses.push(InputEvent::Mouse(mouse_press(at)));
                expected_frames.push(input_mouse(&target, local));
            }
        }
        for divider in &painted.divider_hits {
            for &at in &divider.cells {
                prop_assert_eq!(route(at), RouteDecision::Divider {
                    node_path: divider.node_path.clone(),
                    axis: divider.axis,
                }, "cell {:?}", at);
            }
        }
        let (cols, rows) = scene.viewport;
        for at @ (x, y) in [(0, content.y), (cols - 1, content.y), (content.x, 0), (content.x, rows - 1)] {
            if !(content.x..content.x + content.w).contains(&x)
                || !(content.y..content.y + content.h).contains(&y)
            {
                prop_assert_eq!(route(at), RouteDecision::Miss, "chrome cell {:?}", at);
            }
        }

        // Check dispatch supplies the same inset as paint, rather than merely
        // supplying that inset ourselves to the pure router.
        let mut env = scene.env(None);
        let sent = mouse_runtime().block_on(env.dispatch(presses));
        prop_assert_eq!(sent.frames, expected_frames);
        prop_assert_eq!(env.focused, Some(tid(3)));
    }

    /// 889452572: a hidden pane or a former divider must route to the zoomed leaf.
    #[test]
    fn zoomed_mouse_uses_full_inset_pane_coordinates(
        scene in mouse_scene(),
        offset in any::<(u16, u16)>(),
    ) {
        let content = scene.content();
        let zoomed = scene.state.focus.as_ref().expect("generated focus");
        let tiled = compute_layout_in(&scene.state, content, scene.viewport);
        let mut env = scene.env(Some(zoomed.clone()));
        let render = env.fx.workspace.render_group(Some(zoomed)).expect("render group");
        let mut presses = Vec::new();
        let mut expected_frames = Vec::new();
        let hidden_cells = (1..=3)
            .map(tid)
            .filter(|id| id != zoomed)
            .map(|id| tiled.rects[&id])
            .map(|r| (r.x + offset.0 % r.w, r.y + offset.1 % r.h));
        let divider_cells = tiled.divider_hits.iter().map(|h| h.cells[0]);
        for at @ (x, y) in hidden_cells.chain(divider_cells) {
            let press = mouse_press(at);
            let local = (x - content.x, y - content.y);
            prop_assert_eq!(
                route_mouse_event(&render, content, scene.viewport, &press),
                RouteDecision::Pane {
                    target: zoomed.clone(),
                    pane_x: f64::from(local.0),
                    pane_y: f64::from(local.1),
                    focus_changed: false,
                },
                "cell {:?}", at
            );
            presses.push(InputEvent::Mouse(press));
            expected_frames.push(input_mouse(zoomed, local));
        }
        drop(render);

        // A dispatcher that passes the active tiled group would send to a
        // hidden pane or grab one of the old dividers.
        let sent = mouse_runtime().block_on(env.dispatch(presses));
        prop_assert_eq!(sent.frames, expected_frames);
        prop_assert_eq!(env.focused.as_ref(), Some(zoomed));
        prop_assert!(!sent.repainted && env.fx.drag.is_none());
    }
}
