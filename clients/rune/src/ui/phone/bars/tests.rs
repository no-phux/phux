use super::words::session_position;
use super::*;
use phux_protocol::ids::{ResourceId, SessionId, WindowId};
use phux_protocol::wire::info::{SessionInfo, SessionSnapshot};

#[test]
fn header_names_each_place_once_and_keeps_state_and_positions() {
    use super::words::subtitle;
    assert_eq!(subtitle("work", vec!["work".into()], Some("work")), None);
    assert_eq!(
        subtitle(
            "zsh · phux",
            vec!["phux".into(), "tab 2/5".into()],
            Some("mini")
        )
        .as_deref(),
        Some("tab 2/5 · mini")
    );
    let parts = ["work", "reconnecting", "tab 2/3", "pane 1/2"].map(String::from);
    assert_eq!(
        subtitle("work", parts.into(), Some("mini")).as_deref(),
        Some("reconnecting · tab 2/3 · pane 1/2 · mini")
    );
    assert_eq!(
        subtitle("shell", vec!["mini".into()], Some("mini")).as_deref(),
        Some("mini")
    );
}

#[test]
fn remounting_after_typing_reveals_a_distant_active_tab() {
    let mut desk = crate::test_support::window().with_phone(true);
    let replica = crate::test_support::terminal::Replica::new(80, 24, 12);
    replica.show(&mut desk);
    desk.phone.as_mut().unwrap().keyboard = true;
    desk.connection.tabs.list = (1_u8..=12)
        .map(|n| crate::desk::Tab {
            id: [n; 16],
            name: format!("Build {n}"),
            resources: vec![ResourceId::local(u32::from(n))],
            active: n == 12,
            stacked: Vec::new(),
            locked: false,
        })
        .collect();
    let mut rt = crate::test_support::runtime(
        desk,
        |desk, _| {
            col()
                .w_full()
                .children(tab_pills(desk, &super::super::page_look(desk)))
        },
        (320.0, 568.0),
        rune::Env::new(false, 1.0),
    );
    rt.frame(0.0);
    assert!(rt.find("phone-tabs").is_none());
    rt.update(|d, _| d.phone.as_mut().unwrap().keyboard = false);
    crate::test_support::play(&mut rt, 2.0);
    let strip = rt.presented("phone-tabs").unwrap().0;
    let last = rt
        .presented(&crate::ui::element_keys::phone_tab(11))
        .unwrap()
        .0;
    assert!(last[0] >= strip[0] && last[0] + last[2] <= strip[0] + strip[2] + 0.5);
}

#[test]
fn overflow_reveals_the_shown_pane_and_keeps_split_in_reach() {
    use phux_client_core::layout::{LayoutNode, SplitDir};

    let mut desk = crate::test_support::window().with_phone(true);
    let replica = crate::test_support::terminal::Replica::new(80, 24, 12);
    replica.show(&mut desk);
    desk.phone.as_mut().unwrap().keyboard = false;
    let mut tree = LayoutNode::Leaf(replica.terminal.clone());
    for n in 2..=12 {
        tree = LayoutNode::Split {
            dir: SplitDir::Horizontal,
            ratio: 0.5,
            left: Box::new(LayoutNode::Leaf(ResourceId::local(n))),
            right: Box::new(tree),
        };
    }
    desk.connection.layout = Some(tree);
    let mut rt = crate::test_support::runtime(
        desk,
        |desk, _| {
            col()
                .w_full()
                .children(pane_pills(desk, &super::super::page_look(desk)))
        },
        (320.0, 568.0),
        rune::Env::new(false, 1.0),
    );
    rt.frame(0.0);
    crate::test_support::play(&mut rt, 2.0);
    let strip = rt.presented("phone-panes").unwrap().0;
    let last = rt.presented("phone-pane-chip-11").unwrap().0;
    let split = rt.presented("phone-pane-new").unwrap().0;
    assert!(strip[2] < 12.0 * 44.0);
    assert!(last[2] >= 44.0 && last[3] >= 44.0);
    assert!(last[0] >= strip[0] && last[0] + last[2] <= strip[0] + strip[2] + 0.5);
    assert!(split[0] >= strip[0] + strip[2] && split[0] + split[2] <= 320.0);

    rt.update(|desk, _| {
        desk.connection.shown.as_mut().unwrap().resource = ResourceId::local(12);
    });
    crate::test_support::play(&mut rt, 2.0);
    let first = rt.presented("phone-pane-chip-0").unwrap().0;
    assert!(first[0] >= strip[0] - 0.5 && first[0] + first[2] <= strip[0] + strip[2]);
    assert_eq!(rt.presented("phone-pane-new").unwrap().0, split);
}

#[test]
fn ergonomics_session_position_uses_visible_session_order() {
    let mut desk = crate::test_support::window();
    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(1))
        .with_sessions(vec![
            SessionInfo::new(SessionId::new(1), "work"),
            SessionInfo::new(SessionId::new(2), "quick"),
        ]);
    desk.connection.topology = Some(phux_client_runtime::control::Topology::from_snapshot(
        &snapshot,
    ));
    assert_eq!(
        session_position(&desk, "work"),
        Some("session 1/1".to_owned())
    );
    assert_eq!(session_position(&desk, "quick"), None);
}

fn phone() -> rune::Runtime<Desk> {
    let mut desk = crate::test_support::settings_window().with_phone(true);
    desk.settings_open = false;
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        (393.0, 852.0),
        rune::Env::new(false, 1.0),
    );
    for frame in 0..3 {
        rt.frame(f64::from(frame));
    }
    rt
}

/// The keys of the place's lines on screen.
fn place_lines(rt: &rune::Runtime<Desk>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter_map(|e| e.key)
        .filter(|k| k.starts_with("phone-place-"))
        .collect()
}

/// Before any session exists the bar says nothing about one: no stand-in
/// session called "phux", and the place opens Connections, not a
/// switcher with nothing to switch between.
#[test]
fn with_no_session_the_bar_invents_none() {
    let rt = phone();
    assert!(rt.state.selected_session_name().is_none());
    let lines = place_lines(&rt);
    assert!(!lines.is_empty(), "the place has a title");
    assert!(
        lines.iter().all(|k| !k.contains("phux")),
        "no session named for it: {lines:?}"
    );
    let place = crate::ui::element(&rt, "phone-place");
    assert_eq!(place.label.as_deref(), Some("Connections"));
}

#[test]
fn an_untitled_native_terminal_keeps_the_computer_and_progress_on_separate_lines() {
    let (_client, mut rt) = crate::test_support::input_fixture_showing("❯ ");
    rt.set_viewport((320.0, 340.0), 2.0);
    rt.update(|d, tx| {
        d.phone = Some(crate::desk::phone::Phone::default());
        d.native = Some(crate::mobile::Platform::test());
        d.set_accessibility(true, "UICTContentSizeCategoryAccessibilityXXXL");
        tx.instant();
    });
    crate::test_support::drive::settle_ticks(&mut rt);
    let lines = place_lines(&rt);
    let machine = rt.state.machines.label();
    assert!(
        lines.contains(&format!("phone-place-title-{machine}")),
        "{lines:?}"
    );
    assert!(
        lines.contains(&"phone-place-detail-Connecting…".to_owned()),
        "{lines:?}"
    );
}
