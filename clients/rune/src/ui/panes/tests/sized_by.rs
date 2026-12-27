//! A desktop pane letterboxed by another client's size names that client in
//! the margin and offers `"Lock view size"` to take the size back
//! (`phux.sized-by/v1`, #2964).

use phux_client_runtime::control::SizedBy;
use phux_protocol::ids::ResourceId;

use crate::test_support::drive::settle;

#[test]
fn a_phone_window_never_shows_the_desktop_letterbox_note() {
    let replica = crate::test_support::terminal::Replica::new(30, 10, 1);
    let mut desk = crate::test_support::window().with_phone(true);
    replica.show(&mut desk);
    let mut pane = crate::test_support::server::bare_pane(
        replica.terminal.local_id().expect("local"),
        1,
        "work",
    );
    pane.sized_by = SizedBy::parse(br#"{"client":9,"platform":"macos"}"#);
    let mut topology = crate::desk::topology(
        vec![crate::test_support::server::session(1, "work", 1)],
        vec![pane],
    );
    crate::test_support::server::terminal_resources(&mut topology);
    desk.connection.topology = Some(topology);
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        (393.0, 852.0),
        rune::Env::new(true, 3.0),
    );
    settle(&mut rt);
    assert!(
        rt.presented(&format!("sized-by-{}", ResourceId::local(1)))
            .is_none()
    );
}
