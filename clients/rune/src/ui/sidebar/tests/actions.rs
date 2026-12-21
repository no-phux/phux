use super::*;

/// A one-row session drawn as its merged row, with the chosen
/// `session_actions` preference and a pane that needs you.
fn merged_row(actions: bool) -> rune::Runtime<Desk> {
    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    desk.settings.session_actions = Some(actions);
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        (1100.0, 720.0),
        rune::Env::new(true, 1.0),
    );
    rt.frame(0.0);
    let session = crate::test_support::server::session(1, "work", 1);
    let pane = crate::test_support::server::pane(
        1,
        &session,
        "Review deployment logs",
        Some("~/workspace/api"),
    );
    let mut topology = crate::desk::topology(vec![session], vec![pane]);
    crate::test_support::server::terminal_resources(&mut topology);
    rt.update(move |d, _| {
        d.views.spec.merge_single = true;
        d.connection.topology = Some(topology);
        d.activities.apply(
            &crate::test_support::server::agent(1, "opencode", "blocked"),
            &[],
        );
    });
    for t in [0.0, 1.0] {
        rt.frame(t);
    }
    rt
}

fn opacity(rt: &rune::Runtime<Desk>, key: &str) -> f32 {
    rt.presented(key)
        .unwrap_or_else(|| panic!("missing {key}"))
        .1
}

#[test]
fn row_session_actions_wait_under_the_pointer_only_when_the_preference_is_off() {
    let key = phux_protocol::ids::SessionKey::new([1; 16]).unwrap();
    let plus = element_keys::session_new_terminal(key);
    let close = element_keys::session_close(key);
    for (actions, visible) in [(false, false), (true, true)] {
        let mut rt = merged_row(actions);
        rt.pointer_move(700.0, 500.0);
        crate::test_support::drive::settle(&mut rt);
        for control in [&plus, &close] {
            let shown = opacity(&rt, control);
            if visible {
                assert!(shown > 0.99, "{control} explicit always-show: {shown}");
            } else {
                assert!(shown < 0.01, "{control} waits for the row: {shown}");
            }
        }
    }
}

#[test]
fn hovered_row_actions_keep_geometry_attention_and_accessibility() {
    let mut rt = merged_row(false);
    let key = phux_protocol::ids::SessionKey::new([1; 16]).unwrap();
    let plus = element_keys::session_new_terminal(key);
    let close = element_keys::session_close(key);
    let row_key = element_keys::sidebar_row(&ResourceId::local(1));
    rt.pointer_move(700.0, 500.0);
    crate::test_support::drive::settle(&mut rt);
    let rect = |rt: &rune::Runtime<Desk>, key: &str| {
        rt.presented(key)
            .unwrap_or_else(|| panic!("missing {key}"))
            .0
    };
    let initial = [&row_key, &plus, &close].map(|key| rect(&rt, key));
    assert!(opacity(&rt, &plus) < 0.01 && opacity(&rt, &close) < 0.01);
    // Hidden controls stay in the accessibility tree with their names and
    // actions, and their slot keeps its width.
    let tree = rt.accessibility_json();
    for (control, name) in [(&plus, "New pane in work"), (&close, "Close session work")] {
        let node = crate::ui::keyed(&tree, control).unwrap_or_else(|| panic!("{control}"));
        assert_eq!(node["role"], "button", "{node}");
        assert_eq!(node["name"], name, "{node}");
        assert!(lists(node, "actions", "click"), "{node}");
    }
    assert!(rt.accessibility_action(&close, rune::a11y::Action::Click, None));
    // Attention stays whole and in tone while the actions hide.
    let row = crate::ui::element(&rt, &row_key);
    let prefix = format!("{}/", row.path);
    let attention = rt
        .elements()
        .into_iter()
        .find(|e| e.path.starts_with(&prefix) && e.text.as_deref() == Some("needs you"))
        .expect("attention word");
    assert!(attention.opacity > 0.99);
    assert!((attention.visible[2] - attention.rect[2]).abs() < 0.01);
    let tools = crate::ui::element(&rt, "session-tools");
    assert!(attention.rect[0] + attention.rect[2] <= tools.rect[0] + 0.01);
    // Hover reveals both without moving anything.
    let (x, y) = rt.find(&row_key).unwrap();
    rt.pointer_move(x, y);
    crate::test_support::drive::settle(&mut rt);
    assert!(opacity(&rt, &plus) > 0.99 && opacity(&rt, &close) > 0.99);
    let hovered = [&row_key, &plus, &close].map(|key| rect(&rt, key));
    for (before, after) in initial.iter().zip(hovered.iter()) {
        assert!(
            before
                .iter()
                .zip(after.iter())
                .all(|(a, b)| (a - b).abs() < 0.01),
            "the reserved action slot moved: {before:?} -> {after:?}"
        );
    }
    rt.pointer_move(700.0, 500.0);
    crate::test_support::drive::settle(&mut rt);
    assert!(opacity(&rt, &plus) < 0.01 && opacity(&rt, &close) < 0.01);
}

#[test]
fn keyboard_focus_reveals_row_actions_without_a_pointer() {
    let mut rt = merged_row(false);
    let key = phux_protocol::ids::SessionKey::new([1; 16]).unwrap();
    let plus = element_keys::session_new_terminal(key);
    let close = element_keys::session_close(key);
    let row_key = element_keys::sidebar_row(&ResourceId::local(1));
    for _ in 0..80 {
        let at = focused(&mut rt);
        if at.as_deref() == Some(row_key.as_str()) || at.as_deref() == Some("select-session-1") {
            break;
        }
        rt.key(rune::KeyEvent {
            key: rune::Key::Tab,
            mods: rune::Mods::default(),
        });
        rt.frame(0.0);
    }
    crate::test_support::drive::settle(&mut rt);
    let at = focused(&mut rt);
    assert!(
        at.as_deref() == Some(row_key.as_str()) || at.as_deref() == Some("select-session-1"),
        "Tab reaches the row or its session heading: {at:?}"
    );
    assert!(
        opacity(&rt, &plus) > 0.99 && opacity(&rt, &close) > 0.99,
        "focus reveals the row's hover-only actions"
    );
}

#[test]
fn session_header_actions_wait_for_hover_only_when_the_preference_is_off() {
    let key = phux_protocol::ids::SessionKey::new([1; 16]).unwrap();
    let plus = element_keys::session_new_terminal(key);
    let close = element_keys::session_close(key);
    for (actions, visible) in [(false, false), (true, true)] {
        let mut rt = listed(true);
        rt.update(|d, _| d.settings.session_actions = Some(actions));
        crate::test_support::drive::settle(&mut rt);
        rt.pointer_move(700.0, 500.0);
        crate::test_support::drive::settle(&mut rt);
        for control in [&plus, &close] {
            let shown = opacity(&rt, control);
            if visible {
                assert!(shown > 0.99, "{control} explicit always-show: {shown}");
            } else {
                assert!(shown < 0.01, "{control} waits for the header: {shown}");
            }
        }
        let before = rt.presented(&plus).unwrap().0;
        let (x, y) = rt.find("select-session-1").unwrap();
        rt.pointer_move(x, y);
        crate::test_support::drive::settle(&mut rt);
        assert!(
            opacity(&rt, &plus) > 0.99 && opacity(&rt, &close) > 0.99,
            "hovering the session heading reveals its actions"
        );
        let after = rt.presented(&plus).unwrap().0;
        assert!(
            before
                .iter()
                .zip(after.iter())
                .all(|(a, b)| (a - b).abs() < 0.01),
            "the header action slot moved: {before:?} -> {after:?}"
        );
    }
}

#[test]
fn merged_row_keeps_title_above_quiet_metadata_and_attention_in_tone() {
    let rt = merged_row(false);
    let row_key = element_keys::sidebar_row(&ResourceId::local(1));
    let row = crate::ui::element(&rt, &row_key);
    let prefix = format!("{}/", row.path);
    let inside = |rt: &rune::Runtime<Desk>, words: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.path.starts_with(&prefix) && e.text.as_deref() == Some(words))
            .unwrap_or_else(|| panic!("missing {words}"))
    };
    let title = inside(&rt, "Review deployment logs");
    let session = inside(&rt, "work");
    let attention = inside(&rt, "needs you");
    let title_size = title.text_style.unwrap().size;
    assert!(
        title_size > session.text_style.unwrap().size,
        "title leads its session label"
    );
    assert!(
        title_size > attention.text_style.unwrap().size,
        "title leads its metadata"
    );
    let ink = tokens(true, None);
    assert_eq!(
        attention.text_color,
        Some(ink.status.tone(phux_design::Tone::NeedsYou).ink),
        "attention keeps its status tone"
    );
    assert!(attention.opacity > 0.99, "attention stays visible at rest");
}

/// A terminal with its paired OpenCode conversation, whose leading tile is
/// the same OpenCode mark.
fn paired_row() -> rune::Runtime<Desk> {
    use phux_client_runtime::control::{AgentSessionDescriptor, ResourceDescriptor};
    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        (1100.0, 720.0),
        rune::Env::new(true, 1.0),
    );
    rt.frame(0.0);
    let session = crate::test_support::server::session(1, "work", 1);
    let pane = crate::test_support::server::pane(1, &session, "Terminal", Some("~/workspace/phux"));
    let mut topology = crate::desk::topology(vec![session], vec![pane]);
    crate::test_support::server::terminal_resources(&mut topology);
    let child = ResourceId::local(2);
    topology.agent_sessions.push(AgentSessionDescriptor {
        id: child.clone(),
        parent: Some(ResourceId::local(1)),
        provider: Some("opencode".to_owned()),
        native_id: Some("ses_paired".to_owned()),
        state: Some("working".to_owned()),
    });
    topology.resources.push(ResourceDescriptor {
        id: child,
        kind: phux_protocol::ids::ResourceKind::AgentSession,
        session_id: 1,
        parent: Some(ResourceId::local(1)),
        title: Some("Fix build".to_owned()),
        cells: None,
    });
    rt.update(move |d, _| {
        d.connection.topology = Some(topology);
        d.activities.apply(
            &crate::test_support::server::agent(1, "opencode", "working"),
            &[],
        );
    });
    for t in [0.0, 1.0] {
        rt.frame(t);
    }
    rt
}

#[test]
fn paired_conversation_does_not_repeat_the_lead_icon_and_keeps_its_target() {
    let rt = paired_row();
    let terminal = element_keys::sidebar_row(&ResourceId::local(1));
    let conversation = element_keys::sidebar_row(&ResourceId::local(2));
    assert!(rt.find(&terminal).is_some() && rt.find(&conversation).is_some());
    let marks = rt
        .elements()
        .into_iter()
        .filter(|e| e.key.as_deref() == Some("phux-identity-opencode"))
        .count();
    assert_eq!(marks, 1, "the paired action repeats the lead tile's mark");
    let action = crate::ui::element(&rt, &conversation);
    assert_eq!(action.label.as_deref(), Some("OpenCode · Fix build"));
    assert_eq!(action.role, "button");
}
