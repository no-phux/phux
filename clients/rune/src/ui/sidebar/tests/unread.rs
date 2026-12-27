use phux_protocol::wire::frame::PaneUnseen;

use super::*;

/// A row whose output nobody has seen wears a quiet dot and says so,
/// until someone looks.
#[test]
fn a_row_with_unseen_output_wears_a_dot_until_seen() {
    use crate::test_support::server;

    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    let session = server::session(1, "work", 2);
    let panes = vec![
        server::pane(1, &session, "build", Some("~/api")),
        server::pane(2, &session, "tests", Some("~/api")),
    ];
    let mut topology = crate::desk::topology(vec![session], panes);
    server::terminal_resources(&mut topology);
    let printed = ResourceId::local(2);
    desk.connection.topology = Some(topology);
    desk.activities.marked(&printed, Some(PaneUnseen::Output));
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        (1100.0, 720.0),
        rune::Env::new(true, 1.0),
    );
    for frame in 0..4 {
        rt.frame(f64::from(frame));
    }
    assert!(crate::ui::seen(&rt, "row-unread").is_some(), "dotted");
    let said = crate::ui::element(&rt, &element_keys::sidebar_row(&printed)).label;
    assert!(said.is_some_and(|l| l.ends_with(", new output")));
    rt.update(move |d, _| d.activities.seen(&printed));
    for frame in 4..8 {
        rt.frame(f64::from(frame));
    }
    assert!(crate::ui::seen(&rt, "row-unread").is_none(), "seen");
}
