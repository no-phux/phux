//! Matched header compositions over a populated, real terminal.
use super::*;

#[test]
fn phone_header_allocates_its_inner_width_to_the_current_pane_name() {
    for width in [320.0, 393.0] {
        let (_, mut rt) = detailed();
        rt.set_viewport((width, 568.0), 1.0);
        rt.update(crate::desk::Desk::title);
        settle_for_snapshot(&mut rt);
        let capsule = rt.presented("phone-place").unwrap().0;
        let name = rt
            .elements()
            .into_iter()
            .find(|e| e.text.as_deref() == Some("editor"))
            .expect("the focused pane's title");
        let space = phux_design::tokens::SPACE;
        assert!((name.rect[0] - capsule[0] - space.s2).abs() < 0.5);
        assert!(name.rect[0] + name.rect[2] <= capsule[0] + capsule[2] - space.s2 + 0.5);
        assert_eq!(
            name.visible, name.rect,
            "the title's full allocation is visible"
        );
    }
}

#[test]
fn phone_header_companion_is_a_full_touch_target_and_navigates_without_typing() {
    use phux_client_core::layout::{LayoutNode, SplitDir};

    for (width, native) in [(320.0, false), (393.0, true)] {
        let (client, mut rt) = detailed();
        rt.set_viewport((width, 480.0), if native { 2.0 } else { 1.0 });
        rt.update(|d, tx| {
            if native {
                d.native = Some(crate::mobile::Platform::test());
            }
            let phone = d.phone.as_mut().unwrap();
            phone.keyboard = false;
            let tree = LayoutNode::Split {
                dir: SplitDir::Horizontal,
                ratio: 0.56,
                left: Box::new(LayoutNode::Leaf(ResourceId::local(1))),
                right: Box::new(LayoutNode::Leaf(ResourceId::local(2))),
            };
            phone.tree = Some(tree.clone());
            d.connection.layout = Some(tree);
            let topology = d.connection.topology.as_mut().unwrap();
            topology.panes[1].name = Some("bypane".into());
            topology.panes[1].parent = Some(ResourceId::local(1));
            d.title(tx);
        });
        settle_for_snapshot(&mut rt);
        assert!(rt.find("phone-companion").is_none(), "off by default");
        let lab = phux_config_core::labs::lab(phux_config_core::labs::BYPANE_COMPANION).unwrap();
        rt.update(|d, _| d.toggle_lab(lab));
        settle_for_snapshot(&mut rt);
        let button = rt.presented("phone-companion").expect("companion button").0;
        let title = rt.presented("phone-place").expect("pane title").0;
        assert!(button[2] >= 44.0 && button[3] >= 44.0, "{button:?}");
        assert!(title[0] + title[2] <= button[0] + 0.5);
        assert!(
            rt.accessibility_json()
                .to_string()
                .contains("Open bypane companion")
        );
        tap(&mut rt, "phone-companion", 0.1);
        assert!(
            rt.state
                .connection
                .wanted
                .as_ref()
                .is_some_and(|(id, _)| *id == ResourceId::local(2))
                || rt.state.shown_resource() == Some(&ResourceId::local(2))
        );
        no_terminal_input(&client);
    }
}

#[test]
fn phone_header_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for (size, scale, native) in [
        ((393, 852), 1, false),
        ((320, 568), 1, false),
        // UIKit has already removed the status/home safe areas and keyboard.
        ((393, 480), 2, true),
        ((320, 340), 2, true),
    ] {
        for (appearance, theme) in [
            ("dark", crate::theme::find("phux")),
            ("light", crate::theme::find("phux-light")),
        ] {
            for state in [
                "quiet",
                "waiting",
                "split",
                "companion",
                "keyboard",
                "large-text",
                "empty",
            ] {
                let (client, mut rt) = fixture();
                let view = rt.state.connection.shown.as_ref().unwrap().view.unwrap();
                // Chrome follows the published terminal ground, not merely
                // the Settings theme. Exercise a genuinely light terminal too.
                let colors = if appearance == "light" {
                    "\x1b]10;#202124\x07\x1b]11;#f5f6f8\x07"
                } else {
                    "\x1b]10;#e2e3e8\x07\x1b]11;#141519\x07"
                };
                client
                    .feed(phux_wire_fixtures::output(
                        &ResourceId::local(1),
                        1,
                        colors.as_bytes(),
                    ))
                    .unwrap();
                detailed_inventory(&mut rt);
                rt.set_viewport((size.0 as f32, size.1 as f32), scale as f32);
                rt.set_system_reduced_motion(true);
                rt.update(|d, tx| {
                    if native {
                        d.native = Some(crate::mobile::Platform::test());
                    }
                    d.settings.theme = theme;
                    d.phone.as_mut().unwrap().keyboard = state == "keyboard";
                    let topology = d.connection.topology.as_mut().unwrap();
                    topology.resources[0].title = Some("Review authentication".into());
                    topology.panes[0].title = Some("Review authentication".into());
                    if state == "waiting" {
                        d.activities.apply(
                            &crate::test_support::server::agent_named(
                                ResourceId::local(1),
                                "Claude",
                                "blocked",
                            ),
                            &[],
                        );
                    }
                    if state == "companion" {
                        topology.panes[1].name = Some("bypane".into());
                        topology.panes[1].parent = Some(ResourceId::local(1));
                        d.labs
                            .flags
                            .insert(phux_config_core::labs::BYPANE_COMPANION.into(), true);
                    }
                    if matches!(state, "split" | "companion") {
                        use phux_client_core::layout::{LayoutNode, SplitDir};
                        d.phone.as_mut().unwrap().tree = Some(LayoutNode::Split {
                            dir: SplitDir::Horizontal,
                            ratio: 0.5,
                            left: Box::new(LayoutNode::Leaf(ResourceId::local(1))),
                            right: Box::new(LayoutNode::Leaf(ResourceId::local(2))),
                        });
                    }
                    if state == "large-text" {
                        d.set_accessibility(false, "UICTContentSizeCategoryAccessibilityXXXL");
                    }
                    if state == "empty" {
                        d.connection.shown = None;
                        d.machines.current = Some("build workstation".into());
                    }
                    d.title(tx);
                    tx.instant();
                });
                settle_for_snapshot(&mut rt);
                assert_eq!(
                    crate::ui::tokens::Tokens::dark_ground(crate::grid::background(
                        &client.acquire_view(view).unwrap()
                    )),
                    appearance == "dark",
                    "the selected composition really uses its named ground"
                );
                let mut renderer = app_renderer(gpu);
                renderer.paint(
                    &mut rt,
                    (size.0 * scale, size.1 * scale),
                    &format!("header-{state}-{appearance}-native-{native}-{scale}x"),
                );
                no_terminal_input(&client);
            }
        }
    }
}
