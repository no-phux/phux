//! The sidebar as views organize it: what folds, what merges, what the
//! list's arrows can reach, and what counts as drawn for drops and focus.

use phux_protocol::ids::ResourceId;

use super::tests::{focusable, listed};

#[test]
fn view_picker_lists_configured_views_and_reflects_the_pick() {
    let mut rt = listed(true);
    let views = rt.state.views.listed();
    click(&mut rt, "sidebar-view");
    assert!(rt.state.palette_open);
    assert_eq!(rt.state.palette_mode, crate::palette::Mode::SidebarViews);
    let hits = rt.state.palette_hits();
    assert_eq!(hits.len(), views.len());
    for (name, _) in &views {
        assert!(hits.iter().any(|hit| {
            matches!(&hit.item.target, crate::palette::Target::SidebarView(view) if view == name)
        }), "missing {name}");
    }
    let (name, title) = views
        .iter()
        .find(|(name, _)| name != &rt.state.views.name)
        .unwrap();
    let target = crate::palette::Target::SidebarView(name.clone());
    let index = hits
        .iter()
        .position(|hit| hit.item.target == target)
        .unwrap();
    rt.update(|d, tx| d.palette_run(Some(index), tx));
    crate::test_support::drive::settle(&mut rt);
    assert_eq!(&rt.state.views.name, name);
    assert_eq!(
        crate::ui::element(&rt, "sidebar-view").label,
        Some(format!("Sidebar view: {title}"))
    );
}

#[test]
fn empty_session_keeps_its_name_and_state_at_minimum_width() {
    let mut rt = listed(true);
    let name = "Release engineering and nightly qualification";
    rt.update(|d, _| {
        d.settings.sidebar_width = Some(crate::ui::tokens::layout::SIDEBAR_SET.0);
        let top = d.connection.topology.as_mut().unwrap();
        top.sessions
            .push(crate::test_support::server::session(2, name, 2));
    });
    crate::test_support::drive::settle(&mut rt);
    let heading = crate::ui::element(&rt, "select-session-2");
    assert_eq!(heading.label, Some(format!("Session {name}, no panes")));
    let title = rt
        .elements()
        .into_iter()
        .find(|e| e.path.starts_with(&heading.path) && e.text.as_deref() == Some(name))
        .unwrap();
    assert!(title.visible[2] >= phux_design::tokens::SPACE.pointer_min);
}

#[test]
fn navigation_keeps_two_distinct_targets_even_at_minimum_width() {
    let mut rt = listed(false);
    rt.update(|d, _| {
        d.settings.sidebar_width = Some(crate::ui::tokens::layout::SIDEBAR_SET.0);
        d.views.spec.title = Some("A very long custom view title".repeat(4));
    });
    crate::test_support::drive::settle(&mut rt);
    let view = crate::ui::element(&rt, "sidebar-view");
    let switch = crate::ui::element(&rt, "sidebar-switch-session");
    let min = phux_design::tokens::SPACE.pointer_min;
    for button in [&view, &switch] {
        assert!(button.focusable);
        assert!(button.visible[2] >= min && button.visible[3] >= min);
    }
    assert!(view.rect[0] + view.rect[2] <= switch.rect[0]);
    click(&mut rt, "sidebar-switch-session");
    assert!(rt.state.palette_open);
    assert_eq!(rt.state.palette_mode, crate::palette::Mode::Sessions);
}

/// The footer's hairline and controls share the list's inset; at the
/// minimum width the navigation and creation controls adapt without
/// overflowing, and the header keeps its trailing inset.
#[test]
fn footer_layout_aligns_its_inset_and_adapts_without_crowding() {
    let mut rt = listed(false);
    crate::test_support::drive::settle(&mut rt);
    let s2 = phux_design::tokens::SPACE.s2;
    let footer = crate::ui::element(&rt, "sidebar-footer");
    let rule = crate::ui::element(&rt, "sidebar-footer-rule");
    let view = crate::ui::element(&rt, "sidebar-view");
    assert!(
        rule.rect[1] >= footer.rect[1] + s2 - 0.5,
        "the rule sits in flow below the footer's top padding: {:?} in {:?}",
        rule.rect,
        footer.rect
    );
    assert!((rule.rect[0] - (footer.rect[0] + s2)).abs() < 0.5);
    assert!((rule.rect[0] + rule.rect[2] - (footer.rect[0] + footer.rect[2] - s2)).abs() < 0.5);
    assert!((view.rect[0] - rule.rect[0]).abs() < 0.5);
    assert_eq!(
        crate::ui::element(&rt, "sidebar-switch-label")
            .text
            .as_deref(),
        Some("Switch Session")
    );
    let pane = crate::ui::element(&rt, "new-terminal");
    let session = crate::ui::element(&rt, "new-session");
    assert!((pane.rect[1] - session.rect[1]).abs() < 0.5);

    rt.update(|d, _| {
        d.settings.sidebar_width = Some(crate::ui::tokens::layout::SIDEBAR_SET.0);
        d.views.spec.title = Some("A very long custom view title".repeat(4));
    });
    crate::test_support::drive::settle(&mut rt);
    let footer = crate::ui::element(&rt, "sidebar-footer");
    let rule = crate::ui::element(&rt, "sidebar-footer-rule");
    let view = crate::ui::element(&rt, "sidebar-view");
    let switch = crate::ui::element(&rt, "sidebar-switch-session");
    assert!((rule.rect[0] - (footer.rect[0] + s2)).abs() < 0.5);
    assert!((rule.rect[0] + rule.rect[2] - (footer.rect[0] + footer.rect[2] - s2)).abs() < 0.5);
    assert!(view.rect[0] + view.rect[2] <= switch.rect[0] + 0.01);
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("sidebar-switch-label")),
        "the long view title keeps its room at minimum width"
    );
    let min = phux_design::tokens::SPACE.pointer_min;
    for key in [
        "sidebar-view",
        "sidebar-switch-session",
        "new-terminal",
        "new-session",
    ] {
        let el = crate::ui::element(&rt, key);
        assert!(
            el.rect[0] >= footer.rect[0] + s2 - 0.01,
            "{key} overflows left: {:?}",
            el.rect
        );
        assert!(
            el.rect[0] + el.rect[2] <= footer.rect[0] + footer.rect[2] - s2 + 0.01,
            "{key} overflows right: {:?}",
            el.rect
        );
        assert!(
            el.visible[2] >= min && el.visible[3] >= min,
            "{key} target: {:?}",
            el.visible
        );
    }
    let pane = crate::ui::element(&rt, "new-terminal");
    let session = crate::ui::element(&rt, "new-session");
    assert!(
        (pane.rect[1] - session.rect[1]).abs() > 0.5,
        "creation buttons stack at minimum width"
    );
    let body = crate::ui::element(&rt, "sidebar-body");
    let inbox = crate::ui::element(&rt, "inbox-button");
    assert!((inbox.rect[0] + inbox.rect[2] - (body.rect[0] + body.rect[2] - s2)).abs() < 0.5);
}

fn header_path_holds(rt: &rune::Runtime<crate::desk::Desk>, header: &str, row: &str) -> bool {
    let row = crate::ui::element(rt, row);
    row.path.split('/').any(|part| part == header)
}

/// A session whose only tab splits into panes keeps its header: the split
/// row has no room for the session's name, close and fold.
#[test]
fn a_session_of_one_split_tab_keeps_its_header() {
    let mut rt = listed(true);
    rt.update(|d, _| {
        let tab = crate::desk::Tab {
            id: [1; 16],
            name: "1".to_owned(),
            resources: (1..=4).map(ResourceId::local).collect(),
            active: true,
            stacked: Vec::new(),
            locked: false,
        };
        d.connection.tabs.by_session.insert(1, vec![tab]);
    });
    rt.frame(2.0);
    assert!(rt.find("select-session-1").is_some());
    assert!(
        !header_path_holds(
            &rt,
            "session-1",
            &crate::ui::element_keys::sidebar_row(&ResourceId::local(1))
        ),
        "the split row is not drawn inside a merged session line"
    );
}

/// The list's arrows press what they reach, so headings and another
/// machine's sessions take the pointer only.
#[test]
fn headings_and_other_machines_stay_out_of_the_arrows_reach() {
    let mut rt = listed(true);
    rt.update(|d, _| {
        d.machines.hosts = vec![crate::machines::Host {
            name: "mini".to_owned(),
            ssh: None,
            ssh_only: false,
            paused: false,
        }];
        d.machines.glances.insert(
            Some("mini".to_owned()),
            Ok(vec![crate::machines::Glance {
                name: "build".to_owned(),
                terminals: 1,
                running: 0,
            }]),
        );
        d.toggle_fold("host:mini", true);
    });
    rt.frame(2.0);
    assert!(rt.find("host-mini").is_some());
    assert!(!focusable(&rt, "host-mini"));
    assert!(rt.find("glance-mini-build").is_some(), "opened");
    assert!(!focusable(&rt, "glance-mini-build"));
    for (key, depth) in [("host-mini", 1), ("glance-mini-build", 2)] {
        let item = crate::ui::element(&rt, key);
        assert_eq!(item.role, "treeitem");
        assert_eq!(item.level, Some(depth));
    }
}

/// Only what a fold leaves on screen is a drop target or a focus target.
#[test]
fn a_folded_session_keeps_its_header_drawn_and_hides_its_rows() {
    let mut rt = listed(true);
    let drawn = crate::ui::sidebar_drawn(&rt.state);
    assert!(drawn.session(1));
    assert!(drawn.rows.contains(&ResourceId::local(2)));
    let path = {
        let d = &rt.state;
        let key = d.connection.topology.as_ref().unwrap().sessions[0]
            .key
            .unwrap();
        format!(
            "host:{}/session:{}#{key}",
            d.machines.label(),
            d.machines.label()
        )
    };
    rt.update(move |d, _| d.toggle_fold(&path, false));
    rt.frame(2.0);
    let drawn = crate::ui::sidebar_drawn(&rt.state);
    assert!(drawn.session(1), "a folded session's header stays");
    assert!(drawn.rows.is_empty(), "its rows do not");
    assert!(
        rt.find(&crate::ui::element_keys::sidebar_row(&ResourceId::local(2)))
            .is_none()
    );
}

#[test]
fn session_name_and_chevron_share_one_hover_across_the_seam() {
    use crate::test_support::drive::settle;
    use crate::ui::{element, element_keys};
    for dark in [true, false] {
        let mut rt = listed(dark);
        settle(&mut rt);
        let header = element_keys::session_header(1);
        let name = element_keys::select_session(1);
        let fold = element_keys::fold(&session_fold_path(&rt));
        let tools = element_keys::session_new_terminal(
            rt.state.connection.topology.as_ref().unwrap().sessions[0]
                .key
                .unwrap(),
        );
        let (fx, y) = rt.find(&fold).unwrap();
        let (nx, _) = rt.find(&name).unwrap();
        let [left, _, width, _] = element(&rt, &fold).rect;
        let seam = left + width;
        assert!((seam - element(&rt, &name).rect[0]).abs() < 0.01);
        let rest = element(&rt, &header);
        let target_fills = |rt: &rune::Runtime<crate::desk::Desk>| {
            [&name, &fold].map(|key| element(rt, key).effective_fill)
        };
        let idle = target_fills(&rt);
        for x in [nx, seam + 0.5, seam - 0.5, fx, nx] {
            rt.pointer_move(x, y);
            settle(&mut rt);
            let row = element(&rt, &header);
            assert_eq!(row.rect, rest.rect);
            assert!(row.hover > 0.99, "lost header hover at {x}");
            assert_ne!(row.effective_fill, rest.effective_fill);
            assert_eq!(target_fills(&rt), idle, "a second hover at {x}");
            assert!(rt.presented(&tools).unwrap().1 > 0.99);
        }
        rt.pointer_move(500.0, 400.0);
        settle(&mut rt);
        assert!(element(&rt, &header).hover < 0.01);
        assert!(rt.presented(&tools).unwrap().1 < 0.01);
    }
}

/// A click on a session's chevron folds it and a second click opens it,
/// the pointer on the header first, as a hand finds it: the folded
/// chevron stays in sight and in reach under the pointer.
#[test]
fn clicking_a_session_chevron_folds_and_opens_it() {
    let mut rt = listed(true);
    let path = session_fold_path(&rt);
    let fold = crate::ui::element_keys::fold(&path);
    for want in [true, false] {
        let control = crate::ui::element(&rt, &fold);
        let verb = if want { "Collapse" } else { "Expand" };
        assert_eq!(control.label, Some(format!("{verb} session work")));
        assert!(!control.focusable);
        assert_eq!(
            control.rect[3],
            crate::ui::element(&rt, "select-session-1").rect[3]
        );
        click(&mut rt, &fold);
        assert_eq!(rt.state.views.fold(&path), Some(want), "click {want}");
    }
}

/// A session header's ⊕ is under the pointer and asks for a terminal in
/// that session (the spawn itself: `desk::resources::tests::receipts`).
#[test]
fn a_session_header_offers_a_new_terminal_under_the_pointer() {
    let mut rt = listed(true);
    let key = rt.state.connection.topology.as_ref().unwrap().sessions[0]
        .key
        .unwrap();
    let plus = crate::ui::element_keys::session_new_terminal(key);
    click(&mut rt, &plus);
    assert!(rt.find(&plus).is_some());
}

#[test]
fn ergonomics_session_tools_are_visible_and_count_members_not_split_tabs() {
    let mut rt = listed(true);
    rt.update(|d, _| {
        d.settings.session_actions = Some(true);
        let tab = crate::desk::Tab {
            id: [1; 16],
            name: "split".into(),
            resources: (1..=4).map(ResourceId::local).collect(),
            active: true,
            stacked: Vec::new(),
            locked: false,
        };
        d.connection.tabs.by_session.insert(1, vec![tab]);
    });
    rt.frame(2.0);
    let key = rt.state.connection.topology.as_ref().unwrap().sessions[0]
        .key
        .unwrap();
    let plus = crate::ui::element_keys::session_new_terminal(key);
    let close = crate::ui::element_keys::session_close(key);
    assert!(rt.presented(&plus).is_some());
    assert!(rt.presented(&close).is_some());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.label.as_deref() == Some("4 panes"))
    );
    rt.update(|d, _| d.toggle_session_indicators());
    rt.frame(2.0);
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.label.as_deref() == Some("4 panes"))
    );
}

fn session_fold_path(rt: &rune::Runtime<crate::desk::Desk>) -> String {
    let d = &rt.state;
    let key = d.connection.topology.as_ref().unwrap().sessions[0]
        .key
        .unwrap();
    let host = d.machines.label();
    format!("host:{host}/session:{host}#{key}")
}

/// The pointer onto `key`, a pause, then a press and release there.
fn click(rt: &mut rune::Runtime<crate::desk::Desk>, key: &str) {
    rt.pointer_move(500.0, 400.0);
    rt.frame(2.0);
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no {key}"));
    rt.pointer_move(x, y);
    rt.frame(2.0);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(2.0);
}
