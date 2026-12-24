//! The quiet dot a background tab wears for output nobody has seen.

use super::*;

/// A background tab that printed what nobody has seen wears a quiet dot,
/// and says so, until someone looks.
#[test]
fn a_background_tab_with_unseen_output_wears_a_dot_until_seen() {
    use crate::test_support::server;
    use phux_protocol::wire::frame::PaneUnseen;

    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    desk.sidebar_open = false;
    let panes = (1..=2).map(|id| server::bare_pane(id, 1, "work")).collect();
    let mut topology = crate::desk::topology(vec![server::session(1, "work", 2)], panes);
    server::terminal_resources(&mut topology);
    desk.connection.topology = Some(topology);
    let mut tabs = super::tests::named(2, 0);
    for (tab, id) in tabs.iter_mut().zip(1..) {
        tab.resources = vec![ResourceId::local(id)];
    }
    desk.connection.tabs.list = tabs;
    let printed = ResourceId::local(2);
    desk.activities.marked(&printed, Some(PaneUnseen::Output));
    let window = (1100.0, 720.0);
    let mut rt =
        crate::test_support::runtime(desk, crate::ui::view, window, rune::Env::new(false, 1.0));
    for frame in 0..4 {
        rt.frame(f64::from(frame));
    }
    assert!(crate::ui::seen(&rt, "tab-unread").is_some(), "dotted");
    let said = crate::ui::element(&rt, "tab-1").label;
    assert!(said.is_some_and(|l| l.ends_with(", new output")));
    rt.update(move |d, _| d.activities.seen(&printed));
    for frame in 4..8 {
        rt.frame(f64::from(frame));
    }
    assert!(crate::ui::seen(&rt, "tab-unread").is_none(), "seen");
}
