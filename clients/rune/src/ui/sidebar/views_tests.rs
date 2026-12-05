//! The sidebar as views organize it: what folds, what merges, what the
//! list's arrows can reach, and what counts as drawn for drops and focus.

use phux_protocol::ids::ResourceId;

use super::tests::{focusable, listed};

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

/// A click on a session's chevron folds it and a second click opens it,
/// the pointer on the header first, as a hand finds it: the folded
/// chevron stays in sight and in reach under the pointer.
#[test]
fn clicking_a_session_chevron_folds_and_opens_it() {
    let mut rt = listed(true);
    let path = session_fold_path(&rt);
    let fold = crate::ui::element_keys::fold(&path);
    for want in [true, false] {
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
        let tab = crate::desk::Tab {
            id: [1; 16],
            name: "split".into(),
            resources: (1..=4).map(ResourceId::local).collect(),
            active: true,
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
