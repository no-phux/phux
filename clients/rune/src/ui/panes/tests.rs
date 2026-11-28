use super::*;
use rune::Key;

fn leaf(n: u32) -> LayoutNode {
    LayoutNode::Leaf(ResourceId::local(n))
}

fn split(dir: SplitDir, left: LayoutNode, right: LayoutNode) -> LayoutNode {
    LayoutNode::Split {
        dir,
        ratio: 0.5,
        left: Box::new(left),
        right: Box::new(right),
    }
}

#[test]
fn a_split_needs_both_sides_and_its_gutter() {
    // [1 | [2 / 3]]: two panes across, two stacked on the right.
    let tree = split(
        SplitDir::Horizontal,
        leaf(1),
        split(SplitDir::Vertical, leaf(2), leaf(3)),
    );
    assert_eq!(
        least(&tree, [100.0, 40.0]),
        [200.0 + SPACE.card_gap, 80.0 + SPACE.card_gap]
    );
    assert_eq!(
        least(&tree, [0.0; 2]),
        [SPACE.card_gap, SPACE.card_gap],
        "gutters alone"
    );
}

#[test]
fn a_divider_steps_along_its_own_axis() {
    assert!(step_of(&Key::Right, true).is_some_and(|s| s > 0.0));
    assert!(step_of(&Key::Left, true).is_some_and(|s| s < 0.0));
    assert!(step_of(&Key::Down, false).is_some_and(|s| s > 0.0));
    assert!(step_of(&Key::Up, false).is_some_and(|s| s < 0.0));
    // Across its axis an arrow is the window's, not the divider's.
    assert_eq!(step_of(&Key::Up, true), None);
    assert_eq!(step_of(&Key::Right, false), None);
    assert_eq!(step_of(&Key::Enter, true), None);
}

#[test]
fn the_folded_single_pane_keeps_its_actual_ground_without_rounded_corners() {
    let (_, mut rt) = crate::test_support::input_fixture_showing("\x1b]11;#182425\x07");
    rt.state.sidebar_open = false;
    rt.frame(0.0);
    assert!(rt.state.flush());
    let pane = rt.state.connection.shown.as_ref().expect("the pane");
    let frame = crate::ui::element(&rt, &crate::ui::questions::pane_focus(&pane.resource));
    assert!(frame.radius.abs() < f32::EPSILON);
    assert_eq!(frame.fill, crate::theme::color(0x18_24_25));
}

#[test]
fn forced_focus_reads_when_a_program_uses_the_system_text_colour_as_background() {
    let gpu = rune::render::Gpu::headless();
    for dark in [true, false] {
        let mut rt = crate::test_support::runtime(
            crate::test_support::settings_window(),
            |desk, cx| {
                let t = Tokens::for_window(desk, cx);
                card(el(), t.roles.border.control.paint(), Lit::Focused, &t)
            },
            (80.0, 48.0),
            rune::Env::new(dark, 2.0),
        );
        rt.set_system_contrast(Some(crate::test_support::visual::forced_colors(dark)));
        rt.set_srgb_blend(true);
        rt.frame(0.0);
        let pixels = crate::ui::offscreen_as_app(&gpu, &mut rt, (160, 96));
        let red_at = |x: usize| pixels[(48 * 160 + x) * 4];
        assert!(red_at(5).abs_diff(red_at(20)) > 127, "{dark}");
    }
}

#[test]
fn find_stays_clickable_when_a_real_split_is_too_narrow_to_hold_it() {
    use crate::test_support::server::settle;
    let replica = crate::test_support::terminal::Replica::new(120, 40, 4);
    let mut desk = crate::test_support::window();
    desk.connection.client = Some(std::sync::Arc::clone(&replica.client));
    desk.connection
        .seed_view_sources(vec![1; 16], &replica.sources);
    for (id, view) in (2..=4).zip(replica.views.iter().skip(1)) {
        desk.connection
            .others
            .insert(ResourceId::local(id), Some(*view));
    }
    let across = |a, b| split(SplitDir::Horizontal, a, b);
    desk.connection.layout = Some(across(across(leaf(1), leaf(2)), across(leaf(3), leaf(4))));
    desk.connection.shown = Some(crate::desk::Shown {
        resource: replica.terminal.clone(),
        view: Some(replica.views[0]),
    });
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        (640.0, 360.0),
        rune::Env::new(true, 2.0),
    );
    settle(&mut rt);
    let [width, _] = rt.state.pane_area(&replica.terminal).unwrap();
    assert!(width < crate::ui::tokens::layout::OVERLAY.find_min_w);
    rt.update(|d, _| {
        d.open_find();
        d.connection.find_query.replace_text("no such words");
        d.connection.find_query.focused = true;
    });
    settle(&mut rt);
    let query = crate::ui::element(&rt, "find-query");
    let close = crate::ui::element(&rt, "find-close");
    assert_eq!(query.rect, query.visible);
    assert_eq!(close.rect, close.visible);
    assert!(query.focused);
    rt.set_viewport((1280.0, 720.0), 2.0);
    settle(&mut rt);
    let [width, _] = rt.state.pane_area(&replica.terminal).unwrap();
    assert!(width > crate::ui::tokens::layout::OVERLAY.find_min_w + SPACE.s2);
    let wider = crate::ui::element(&rt, "find-query");
    assert_ne!(query.rect, wider.rect);
    assert_eq!(query.path, wider.path);
    assert!(wider.focused);
    rt.set_viewport((640.0, 360.0), 2.0);
    settle(&mut rt);
    let narrow_again = crate::ui::element(&rt, "find-query");
    assert_eq!(query.path, narrow_again.path);
    assert!(narrow_again.focused);
    assert_eq!(rt.state.connection.find_query.text, "no such words");
    let (x, y) = rt.find("find-close").unwrap();
    assert!(rt.element_at(x, y).unwrap().path().contains("find-close"));
    assert!(rt.accessibility_action("find-close", rune::accesskit::Action::Click, None));
    assert!(rt.state.connection.find.is_none());
}
