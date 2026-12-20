//! A desktop pane letterboxed by another client's size names that client in
//! the margin and offers `"Lock view size"` to take the size back
//! (`phux.sized-by/v1`, #2964).

use phux_client_runtime::control::SizedBy;
use phux_protocol::ids::{ClientId, ResourceId};
use phux_protocol::wire::frame::{FrameKind, Scope, VIEW_SIZE_LOCK_KEY};
use rune::Runtime;

use crate::desk::Desk;
use crate::test_support::drive::settle;

fn letterboxed_window(
    cols: u16,
    rows: u16,
) -> (std::sync::Arc<phux_client_runtime::Client>, Runtime<Desk>) {
    let replica = crate::test_support::terminal::Replica::new(cols, rows, 1);
    let mut desk = crate::test_support::window();
    desk.sidebar_open = false;
    replica.show(&mut desk);
    desk.connection.view_size.own_client = Some(ClientId::new(3));
    let pane = replica.terminal.clone();
    let mut topology = crate::desk::topology(
        vec![crate::test_support::server::session(1, "work", 1)],
        vec![crate::test_support::server::bare_pane(
            pane.local_id().expect("local"),
            1,
            "work",
        )],
    );
    crate::test_support::server::terminal_resources(&mut topology);
    desk.connection.topology = Some(topology);
    let client = std::sync::Arc::clone(&replica.client);
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        (900.0, 600.0),
        rune::Env::new(true, 1.0),
    );
    settle(&mut rt);
    (client, rt)
}

fn set_sized_by(rt: &mut Runtime<Desk>, record: Option<&[u8]>) {
    rt.update(|desk, _| {
        let pane = desk
            .connection
            .topology
            .as_mut()
            .expect("topology")
            .panes
            .first_mut()
            .expect("pane");
        pane.sized_by = record.and_then(SizedBy::parse);
    });
    settle(rt);
}

#[test]
fn a_letterboxed_desktop_pane_names_the_phone_and_locks_view_size_on_press() {
    let (client, mut rt) = letterboxed_window(44, 16);
    let pane = rt.state.shown_resource().expect("pane").clone();
    let note_key = format!("sized-by-{pane}");
    let text_key = format!("sized-by-text-{pane}");
    let lock_key = format!("sized-by-lock-{pane}");

    assert!(
        rt.presented(&note_key).is_none(),
        "no sizer recorded yet: nothing shown"
    );

    set_sized_by(
        &mut rt,
        Some(br#"{"client":7,"client_name":"phux-rune/0.1.95","platform":"ios"}"#),
    );
    let note = crate::ui::element(&rt, &note_key);
    let label = crate::ui::element(&rt, &text_key);
    let lock = crate::ui::element(&rt, &lock_key);
    assert_eq!(label.text.as_deref(), Some("Sized by phux-rune's phone"));
    assert_eq!(lock.rect, lock.visible, "the lock button is clickable");

    // The note sits in the bottom letterbox margin below the grid cells.
    let grid_origin = rt.state.connection.origins[&pane];
    let grid_bottom = grid_origin[1] + 16.0 * rt.state.metrics().cell_h;
    assert!(
        note.rect[1] >= grid_bottom - 0.5,
        "note {:?} must sit below grid bottom {grid_bottom}",
        note.rect
    );

    // Pressing "Lock view size" claims phux.view.size-lock/v1 = true.
    let _ = crate::test_support::sent(&client);
    let (x, y) = rt.find(&lock_key).expect("lock button");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert!(rt.state.connection.view_size.locked);
    assert!(
        rt.presented(&lock_key).is_none(),
        "once locked, the button no longer offers locking again"
    );
    let locked_wire = crate::test_support::sent(&client).into_iter().any(|frame| {
        matches!(
            frame,
            FrameKind::SetMetadata {
                scope: Scope::Global,
                key,
                value,
                ..
            } if key == VIEW_SIZE_LOCK_KEY && value == b"true"
        )
    });
    assert!(locked_wire, "pressing the button must send the size lock");
}

#[test]
fn own_sizer_full_pane_and_phone_show_no_letterbox_note() {
    let (_, mut rt) = letterboxed_window(44, 16);
    let pane = rt.state.shown_resource().expect("pane").clone();
    let note_key = format!("sized-by-{pane}");

    // Own client id: never names itself.
    set_sized_by(
        &mut rt,
        Some(br#"{"client":3,"client_name":"phux-rune","platform":"macos"}"#),
    );
    assert!(rt.presented(&note_key).is_none(), "own client hides note");

    // Another client appears, then leaves (record deleted).
    set_sized_by(&mut rt, Some(br#"{"client":9,"platform":"ios"}"#));
    assert_eq!(
        crate::ui::element(&rt, &format!("sized-by-text-{pane}"))
            .text
            .as_deref(),
        Some("Sized by a phone")
    );
    set_sized_by(&mut rt, None);
    assert!(
        rt.presented(&note_key).is_none(),
        "deleted record clears note"
    );

    // A pane that fills its slot shows no letterbox note even with another sizer.
    let (_, mut full_rt) = letterboxed_window(200, 80);
    let full_pane = full_rt.state.shown_resource().expect("pane").clone();
    set_sized_by(
        &mut full_rt,
        Some(br#"{"client":9,"client_name":"phux-rune","platform":"ios"}"#),
    );
    assert!(
        full_rt
            .presented(&format!("sized-by-{full_pane}"))
            .is_none(),
        "no letterbox margin when the pane fills its slot"
    );
}

#[test]
fn a_narrow_full_height_pane_places_the_note_in_the_right_margin() {
    let (_, mut rt) = letterboxed_window(30, 80);
    let pane = rt.state.shown_resource().expect("pane").clone();
    set_sized_by(
        &mut rt,
        Some(br#"{"client":7,"client_name":"phux-rune/1.0","platform":"android"}"#),
    );
    let note = crate::ui::element(&rt, &format!("sized-by-{pane}"));
    let grid_origin = rt.state.connection.origins[&pane];
    let grid_right = grid_origin[0] + 30.0 * rt.state.metrics().cell_w;
    assert!(
        note.rect[0] >= grid_right - 0.5,
        "note {:?} must sit to the right of grid right {grid_right}",
        note.rect
    );
    assert_eq!(
        crate::ui::element(&rt, &format!("sized-by-text-{pane}"))
            .text
            .as_deref(),
        Some("Sized by phux-rune's phone")
    );
}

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

#[test]
fn a_wire_sized_by_update_reaches_the_window_and_filters_own_client() {
    use phux_protocol::caps::{Layer, LayerSet, ServerCapabilities};
    use phux_protocol::wire::frame::RESOURCE_SIZED_BY_KEY;
    let caps =
        ServerCapabilities::new().with_layers(LayerSet::with(&[Layer::L1, Layer::L2, Layer::L3]));
    let replica = crate::test_support::terminal::Replica::with_capabilities(44, 16, 1, caps);
    let mut desk = crate::test_support::window();
    desk.sidebar_open = false;
    replica.show(&mut desk);
    let client = std::sync::Arc::clone(&replica.client);
    let pane = replica.terminal.clone();
    let own = client
        .with_control(|control| control.attached_client_id())
        .expect("attached client id");
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        (900.0, 600.0),
        rune::Env::new(true, 1.0),
    );
    settle(&mut rt);

    let deliver = |rt: &mut Runtime<Desk>, value: Option<Vec<u8>>| {
        client
            .feed(FrameKind::MetadataChanged {
                scope: Scope::Resource(pane.clone()),
                key: RESOURCE_SIZED_BY_KEY.to_owned(),
                value,
                actor: None,
            })
            .unwrap();
        rt.update(|desk, tx| {
            desk.poll(0.0, tx);
        });
        settle(rt);
    };

    let other = own.get().wrapping_add(5).max(1);
    let phone = format!(r#"{{"client":{other},"client_name":"phux-rune/0.2","platform":"ios"}}"#);
    deliver(&mut rt, Some(phone.into_bytes()));
    assert_eq!(rt.state.connection.view_size.own_client, Some(own));
    assert_eq!(
        crate::ui::element(&rt, &format!("sized-by-text-{pane}"))
            .text
            .as_deref(),
        Some("Sized by phux-rune's phone")
    );

    let mine = format!(
        r#"{{"client":{},"client_name":"phux-rune/0.2","platform":"macos"}}"#,
        own.get()
    );
    deliver(&mut rt, Some(mine.into_bytes()));
    assert!(
        rt.presented(&format!("sized-by-{pane}")).is_none(),
        "a record naming this connection's own client id clears the note"
    );
}
