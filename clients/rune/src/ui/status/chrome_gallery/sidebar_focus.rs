//! The actual keyboard route from a split's non-leading pane to Inbox.
use super::*;

pub(super) fn focus_sidebar(rt: &mut Runtime<Desk>) {
    let event = rune::KeyEvent {
        key: rune::Key::Command('b'),
        mods: rune::Mods {
            cmd: true,
            logo: cfg!(any(target_os = "macos", target_os = "ios")),
            ctrl: !cfg!(any(target_os = "macos", target_os = "ios")),
            alt: !cfg!(any(target_os = "macos", target_os = "ios")),
            shift: true,
        },
    };
    assert_eq!(
        crate::keys::shortcut(&event.key, event.mods, None),
        Some(crate::keys::Shortcut::FocusSidebar)
    );
    rt.key(event);
    rt.frame(3.0);
}

fn previous(rt: &mut Runtime<Desk>) {
    rt.key(rune::KeyEvent {
        key: rune::Key::Tab,
        mods: rune::Mods {
            shift: true,
            ..rune::Mods::default()
        },
    });
    rt.frame(3.0);
}

fn split_window(size: (u16, u16), dark: bool, mode: &str) -> Runtime<Desk> {
    let mut rt = window(dark);
    rt.on_key = Some(Desk::key);
    rt.poll = Some(|d, _, tx| d.return_keyboard(tx));
    rt.set_system_reduced_motion(true);
    rt.set_viewport((f32::from(size.0), f32::from(size.1)), SCALE);
    rt.update(|d, _| {
        d.pending = None;
        // The attached terminal is @1, but the containing row is led by @2.
        let mut tabs = d.connection.tabs.list.clone();
        tabs[0].resources = [2, 1].map(ResourceId::local).to_vec();
        d.connection.tabs.list.clone_from(&tabs);
        d.connection.tabs.by_session.insert(1, tabs);
        d.connection.layout = Some(LayoutNode::Split {
            dir: SplitDir::Horizontal,
            ratio: 0.55,
            left: Box::new(LayoutNode::Leaf(ResourceId::local(1))),
            right: Box::new(LayoutNode::Leaf(ResourceId::local(2))),
        });
    });
    if mode == "large" {
        rt.update(|d, _| d.set_interface_size(Some(140)));
    }
    if mode == "forced" {
        rt.set_system_contrast(Some(crate::test_support::visual::forced_colors(dark)));
    }
    crate::test_support::drive::settle(&mut rt);
    rt
}

pub(super) fn capture(
    gpu: &rune::render::Gpu,
    renderer: &mut rune::render::Renderer,
    rt: &mut Runtime<Desk>,
    size: (u16, u16),
    name: &str,
) {
    rt.set_srgb_blend(true);
    crate::test_support::drive::settle(rt);
    let pixel_size = (u32::from(size.0) * 2, u32::from(size.1) * 2);
    let pixels = crate::ui::offscreen_as_app_with_renderer(gpu, renderer, rt, pixel_size);
    assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[0] != p[1]));
    crate::test_support::snap::frame("navigation", name, rt, pixel_size, &pixels, name);
}

#[test]
fn sidebar_focus_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for size in [(1100, 720), (640, 360)] {
        for (dark, theme) in [(true, "dark"), (false, "light")] {
            for mode in ["normal", "forced", "large"] {
                let mut rt = split_window(size, dark, mode);
                // Each runtime's glyph uploads belong to its retained renderer.
                let format = rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix();
                let mut renderer = rune::render::Renderer::new(&gpu.device, format);
                renderer.set_srgb_blend(true);
                let prefix = format!("sidebar-focus-{theme}-{mode}");
                let suffix = format!("{}x{}-2x", size.0, size.1);
                capture(
                    gpu,
                    &mut renderer,
                    &mut rt,
                    size,
                    &format!("{prefix}-idle-{suffix}"),
                );
                focus_sidebar(&mut rt);
                capture(
                    gpu,
                    &mut renderer,
                    &mut rt,
                    size,
                    &format!("{prefix}-row-{suffix}"),
                );
                previous(&mut rt);
                capture(
                    gpu,
                    &mut renderer,
                    &mut rt,
                    size,
                    &format!("{prefix}-inbox-focus-{suffix}"),
                );
                rt.key(crate::keys::plain(rune::Key::Text(" ".into())));
                rt.frame(3.0);
                capture(
                    gpu,
                    &mut renderer,
                    &mut rt,
                    size,
                    &format!("{prefix}-inbox-open-{suffix}"),
                );
            }
        }
    }
}

#[test]
fn sidebar_focus_reaches_grouped_row_and_inbox_without_changing_panes() {
    for size in [(1100, 720), (640, 360)] {
        for mode in ["normal", "large", "closed"] {
            let mut rt = split_window(size, true, mode);
            if mode == "closed" {
                rt.update(|d, _| d.sidebar_open = false);
                rt.frame(3.0);
            }
            let narrow = rt.state.sidebar_narrow();
            let sidebar_preference = rt.state.sidebar_open;
            let shown = rt.state.connection.shown.as_ref().unwrap().resource.clone();
            let layout = rt.state.connection.layout.clone();
            let remembered = rt.state.connection.tabs.recent.clone();
            let tab_ids: Vec<_> = rt.state.connection.tabs.list.iter().map(|t| t.id).collect();
            let _ = rt.state.connection.client.as_ref().unwrap().take_outbound();
            focus_sidebar(&mut rt);
            crate::test_support::drive::settle(&mut rt);
            let row = crate::ui::element(
                &rt,
                &crate::ui::element_keys::sidebar_row(&ResourceId::local(2)),
            );
            assert!(row.focused && row.focus_visible, "{size:?}/{mode}: {row:?}");
            if narrow {
                assert_eq!(rt.state.sidebar_open, sidebar_preference);
            }
            assert_eq!(rt.state.connection.shown.as_ref().unwrap().resource, shown);
            assert_eq!(rt.state.connection.layout, layout);
            assert_eq!(rt.state.connection.tabs.recent, remembered);
            assert_eq!(
                rt.state
                    .connection
                    .tabs
                    .list
                    .iter()
                    .map(|t| t.id)
                    .collect::<Vec<_>>(),
                tab_ids
            );
            // A second invocation must not fold a revealed sidebar.
            focus_sidebar(&mut rt);
            assert!(rt.state.sidebar_shown());
            previous(&mut rt);
            assert!(crate::ui::element(&rt, "inbox-button").focused);
            rt.key(crate::keys::plain(rune::Key::Text(" ".into())));
            rt.frame(3.0);
            assert!(rt.state.inbox.open);
            crate::test_support::no_terminal_input(&rt.state);
        }
    }
}

#[test]
fn the_palettes_sidebar_focus_outlives_the_palette() {
    for closed in [false, true] {
        let mut rt = split_window((1100, 720), true, "normal");
        rt.update(|d, _| d.sidebar_open = !closed);
        rt.frame(3.0);
        rt.update(|d, _| d.toggle_palette());
        crate::test_support::drive::settle(&mut rt);
        let action = crate::palette::Target::Action(crate::keys::Shortcut::FocusSidebar);
        rt.update(|d, tx| {
            d.palette_query.replace_text("focus sidebar");
            d.palette_edited();
            d.palette_run_target(action, tx);
        });
        crate::test_support::drive::settle(&mut rt);
        assert!(!rt.state.palette_open);
        let row = crate::ui::element(
            &rt,
            &crate::ui::element_keys::sidebar_row(&ResourceId::local(2)),
        );
        assert!(row.focused && row.focus_visible, "closed={closed}: {row:?}");
    }
}

fn target(rt: &Runtime<Desk>, id: u32) -> Option<(ResourceId, Option<SessionKey>)> {
    crate::ui::sidebar_focus_target(&rt.state, &ResourceId::local(id))
}

#[test]
fn sidebar_focus_keeps_the_shown_child_row_without_unfolding_its_parent() {
    for grouped in [false, true] {
        for mode in ["normal", "large"] {
            let mut rt = split_window((1100, 720), true, mode);
            rt.update(|d, _| {
                d.connection
                    .topology
                    .as_mut()
                    .unwrap()
                    .panes
                    .iter_mut()
                    .find(|p| p.terminal_id == ResourceId::local(1))
                    .unwrap()
                    .parent = Some(ResourceId::local(3));
                if !grouped {
                    d.connection.tabs.by_session.get_mut(&1).unwrap()[0].resources =
                        vec![ResourceId::local(1)];
                }
            });
            rt.frame(3.0);
            let layout = rt.state.connection.layout.clone();
            let _ = rt.state.connection.client.as_ref().unwrap().take_outbound();
            focus_sidebar(&mut rt);
            crate::test_support::drive::settle(&mut rt);
            let lead = ResourceId::local(if grouped { 2 } else { 1 });
            let row = crate::ui::element(&rt, &crate::ui::element_keys::sidebar_row(&lead));
            assert!(row.focused && row.focus_visible);
            assert!(
                !crate::ui::element(
                    &rt,
                    &crate::ui::element_keys::sidebar_row(&ResourceId::local(3))
                )
                .focused,
                "not its parent"
            );
            assert_eq!(
                rt.state.connection.shown.as_ref().unwrap().resource,
                ResourceId::local(1)
            );
            assert_eq!(rt.state.connection.layout, layout);
            previous(&mut rt);
            assert!(crate::ui::element(&rt, "inbox-button").focused);
            rt.key(crate::keys::plain(rune::Key::Text(" ".into())));
            rt.frame(3.0);
            assert!(rt.state.inbox.open);
            crate::test_support::no_terminal_input(&rt.state);
        }
    }
}

#[test]
fn sidebar_focus_uses_available_members_and_agent_precedence() {
    let mut rt = split_window((1100, 720), true, "normal");
    let key = SessionKey::new([1; 16]);
    rt.update(|d, _| {
        // @1 is first, but only the later @2 has an agent.
        d.activities.apply(
            &crate::test_support::server::agent_metadata(ResourceId::local(1), None),
            &[],
        );
        d.connection.tabs.by_session.get_mut(&1).unwrap()[0].resources =
            [1, 2].map(ResourceId::local).to_vec();
    });
    assert_eq!(target(&rt, 1), Some((ResourceId::local(2), key)));
    rt.update(|d, _| {
        d.activities.apply(
            &crate::test_support::server::agent_metadata(ResourceId::local(2), None),
            &[],
        );
    });
    assert_eq!(target(&rt, 2), Some((ResourceId::local(1), key)));
    rt.update(|d, _| {
        d.connection.tabs.by_session.get_mut(&1).unwrap()[0].resources =
            [99, 2, 1].map(ResourceId::local).to_vec();
    });
    assert_eq!(target(&rt, 1), Some((ResourceId::local(2), key)));
    assert_eq!(
        target(&rt, 5),
        Some((ResourceId::local(5), key)),
        "unplaced row"
    );
    assert_eq!(target(&rt, 99), None, "no fabricated row");
    rt.update(|d, _| {
        d.connection.topology.as_mut().unwrap().sessions[0].key = None;
    });
    assert_eq!(target(&rt, 1), Some((ResourceId::local(2), None)));
    rt.update(|d, _| d.connection.tabs.by_session.clear());
    assert_eq!(target(&rt, 1), Some((ResourceId::local(1), None)));
    rt.update(|d, _| d.connection.topology = None);
    assert_eq!(target(&rt, 1), None);
    assert_eq!(
        crate::ui::sidebar_focus_target(&rt.state, &ResourceId::satellite("remote", 1)),
        Some((ResourceId::satellite("remote", 1), None)),
        "federated rows keep their flat identity"
    );
}
