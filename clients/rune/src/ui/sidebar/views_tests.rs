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
