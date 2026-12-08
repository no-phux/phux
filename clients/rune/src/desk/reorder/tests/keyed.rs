//! A tab or a session moved from the keyboard or a screen reader's action
//! sends the drag's own write, and says where it went only when it did.

use phux_client_core::layout::ArrangementDoc;
use rune::Runtime;

use super::*;
use crate::keys::Shortcut;

/// `desk` in a window, framed once.
fn windowed(desk: Desk) -> Runtime<Desk> {
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        (1100.0, 720.0),
        rune::Env::new(false, 1.0),
    );
    rt.frame(0.0);
    rt
}

/// Run `action` and frame, returning what the window's tree now says.
fn after(rt: &mut Runtime<Desk>, action: Shortcut) -> String {
    rt.update(|d, tx| d.shortcut(action, tx));
    rt.frame(1.0);
    rt.accessibility_json().to_string()
}

/// Session 1's arrangement as two tabs, `@7` then `@8`, the first active.
fn two_tabs(client: &Client, desk: &mut Desk) -> [[u8; 16]; 2] {
    let mut doc = ArrangementDoc::single(live(7));
    doc.add_group("second".to_owned(), live(8));
    install_arrangement(client, 1, &doc, 1);
    let ids = [doc.groups[0].id, doc.groups[1].id];
    desk.connection.tabs.list = vec![
        crate::desk::Tab {
            id: ids[0],
            name: "first".into(),
            resources: vec![live(7)],
            active: true,
            locked: false,
        },
        crate::desk::Tab {
            id: ids[1],
            name: "second".into(),
            resources: vec![live(8)],
            active: false,
            locked: false,
        },
    ];
    outbound(client);
    ids
}

/// The group order of the arrangement written for session 1.
fn written_groups(client: &Client) -> Option<Vec<[u8; 16]>> {
    use phux_client_core::layout::wire::{HandleMap, from_protocol};
    let handles = HandleMap::from_pairs([
        (resource_key(7), Some(live(7))),
        (resource_key(8), Some(live(8))),
    ]);
    outbound(client).into_iter().find_map(|frame| match frame {
        FrameKind::Command {
            command:
                Command::ArrangementReplace {
                    arrangement: target,
                    document,
                    ..
                },
            ..
        } if target == arrangement(1) => {
            let doc = from_protocol(&document, &handles).0;
            Some(doc.groups.iter().map(|g| g.id).collect())
        }
        _ => None,
    })
}

#[test]
fn a_tab_moved_from_the_keyboard_writes_the_arrangement_and_says_where() {
    let (client, mut desk) = connected();
    let [first, second] = two_tabs(&client, &mut desk);
    let mut rt = windowed(desk);
    outbound(&client);
    let said = after(&mut rt, Shortcut::MoveTabRight);
    assert_eq!(
        written_groups(&client),
        Some(vec![second, first]),
        "the drag's write, the first tab now second"
    );
    assert!(said.contains("Moved to position 2 of 2"), "{said}");
}

#[test]
fn a_tab_with_no_server_to_write_to_says_it_did_not_move() {
    let (client, mut desk) = connected();
    two_tabs(&client, &mut desk);
    desk.connection.client = None;
    let mut rt = windowed(desk);
    let said = after(&mut rt, Shortcut::MoveTabRight);
    assert_eq!(written_groups(&client), None);
    assert!(said.contains("Tab not moved"), "{said}");
    assert!(!said.contains("Moved to position"), "{said}");
}

#[test]
fn a_session_moved_from_the_keyboard_writes_the_order_and_says_where() {
    let (client, mut desk) = connected();
    show(&mut desk, 7);
    let mut rt = windowed(desk);
    outbound(&client);
    let said = after(&mut rt, Shortcut::MoveSessionDown);
    assert!(outbound(&client).iter().any(|f| matches!(f,
        FrameKind::SetMetadata { scope: Scope::Global, key: metadata_key, value, .. }
        if metadata_key == SESSION_ORDER_KEY && session_order::decode(Some(value)) == vec![key(2), key(1)]
    )));
    assert!(said.contains("Moved to position 2 of 2"), "{said}");
}

#[test]
fn a_session_with_no_server_to_write_to_says_it_did_not_move() {
    let (client, mut desk) = connected();
    show(&mut desk, 7);
    desk.connection.client = None;
    let mut rt = windowed(desk);
    outbound(&client);
    let said = after(&mut rt, Shortcut::MoveSessionDown);
    assert!(outbound(&client).is_empty());
    assert!(
        rt.state.connection.reorder.written.is_none(),
        "no order held"
    );
    assert!(said.contains("Session not moved"), "{said}");
    assert!(!said.contains("Moved to position"), "{said}");
}
