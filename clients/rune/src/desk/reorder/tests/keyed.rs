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
            stacked: Vec::new(),
            locked: false,
        },
        crate::desk::Tab {
            id: ids[1],
            name: "second".into(),
            resources: vec![live(8)],
            active: false,
            stacked: Vec::new(),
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

fn sidebar_window(client: &Client, mut desk: Desk) -> Runtime<Desk> {
    let topology = desk.connection.topology.as_mut().unwrap();
    let mut document = topology.resources[0].clone();
    document.id = live(8);
    document.kind = phux_protocol::ResourceKind::AccessibilityTree;
    document.cells = None;
    topology.resources.push(document);
    desk.refresh_resources(client);
    let tabs = desk.connection.tabs.list.clone();
    desk.connection.tabs.by_session.insert(1, tabs);
    let mut rt = windowed(desk);
    crate::test_support::drive::settle(&mut rt);
    rt
}

#[test]
fn reordering_a_background_session_updates_only_its_rows_and_document() {
    let (client, mut desk) = connected();
    advertise_membership(&client, 2);
    let mut doc = ArrangementDoc::single(live(7));
    doc.add_group("second".into(), live(8));
    install_arrangement(&client, 2, &doc, 1);
    let [a, b] = [doc.groups[0].id, doc.groups[1].id];
    push_tab(&mut desk, a, "first", vec![live(7)]);
    push_tab(&mut desk, b, "second", vec![live(8)]);
    let background = std::mem::take(&mut desk.connection.tabs.list);
    desk.connection.tabs.by_session.insert(2, background);
    outbound(&client);
    desk.reorder_rows(Grab::Resource(7, key(2)), Grab::Resource(8, key(2)), key(2));
    let written = written_arrangement(&client);
    assert_eq!([written.groups[0].id, written.groups[1].id], [b, a]);
    assert_eq!(desk.connection.tabs.by_session[&2][0].id, b);
    assert!(desk.connection.tabs.list.is_empty());
    assert_eq!(client.selected_session(), Some(1));
}

#[test]
fn a_strip_drag_cannot_transfer_a_pane_added_after_pickup() {
    let (client, mut desk) = connected();
    let id = [9; 16];
    push_tab(&mut desk, id, "split", vec![live(7)]);
    let grab = Grab::Tab(id);
    desk.drag_at(grab, Phase::Down, [250.0, 15.0], false);
    desk.drag_at(grab, Phase::Move, [50.0, 160.0], false);
    assert_eq!(
        desk.connection.reorder.target(),
        Some(Grab::Session(key(2)))
    );
    desk.connection.tabs.list[0].resources.push(live(8));
    desk.drag_at(grab, Phase::Up, [50.0, 160.0], false);
    assert!(outbound(&client).is_empty());
    assert!(desk.connection.reorder.held.is_none());
}

#[test]
fn editing_a_split_while_it_is_held_cancels_its_move() {
    let (client, mut desk) = connected();
    let tab = [9; 16];
    push_tab(&mut desk, tab, "split", vec![live(7), live(8)]);
    desk.connection
        .tabs
        .by_session
        .insert(1, desk.connection.tabs.list.clone());
    let grab = Grab::Split(tab, key(1));
    desk.drag_at(grab, Phase::Down, [50.0, 80.0], false);
    desk.drag_at(grab, Phase::Move, [50.0, 160.0], false);
    desk.connection.tabs.by_session.get_mut(&1).unwrap()[0]
        .resources
        .pop();
    desk.drag_at(grab, Phase::Up, [50.0, 160.0], false);
    assert!(outbound(&client).is_empty());
    assert!(desk.connection.reorder.held.is_none());
}

#[test]
fn split_title_drags_the_whole_tab_to_an_empty_session() {
    let (client, mut desk) = connected();
    let tab = [9; 16];
    push_tab(&mut desk, tab, "split", vec![live(7), live(8)]);
    let mut rt = sidebar_window(&client, desk);
    let title = crate::ui::element(&rt, "sidebar-resource-title").rect;
    let (x, y) = rt.find("select-session-2").unwrap();
    outbound(&client);
    rt.pointer_down(title[0] + 1.0, title[1] + title[3] / 2.0);
    rt.pointer_move(x, y);
    rt.frame(0.016);
    assert_eq!(
        rt.state.connection.reorder.held,
        Some((Grab::Split(tab, key(1)), Grab::Session(key(2))))
    );
    assert!(outbound(&client).is_empty());
    rt.pointer_up(x, y);
    crate::test_support::drive::settle(&mut rt);
    let frames = outbound(&client);
    assert!(frames.iter().any(|frame| matches!(frame,
        FrameKind::Command { command: Command::ResourceMoveMany { items, to, .. }, .. }
        if *to == key(2) && items.iter().map(|item| item.resource).collect::<Vec<_>>() == vec![resource_key(7), resource_key(8)]
    )), "{frames:?}");
}

#[test]
fn sidebar_drag_reorders_tabs_without_switching_or_moving_membership() {
    let (client, mut desk) = connected();
    let [first, second] = two_tabs(&client, &mut desk);
    let mut rt = sidebar_window(&client, desk);
    let row = |n| crate::ui::element_keys::sidebar_row(&live(n));
    let (x, y) = rt.find(&row(7)).unwrap();
    let (tx, ty) = rt.find(&row(8)).unwrap();
    assert!(ty > y);
    outbound(&client);
    rt.pointer_down(x, y);
    rt.pointer_move(tx, ty);
    rt.frame(0.016);
    assert_eq!(
        rt.state.connection.reorder.target(),
        Some(Grab::Resource(8, key(1)))
    );
    assert!(outbound(&client).is_empty());
    let lift = rt.state.lift(0.0).unwrap();
    assert!(
        matches!(lift.stance(Some(Grab::Resource(8, key(1))), Some(key(1))), Stance::Aside(dy) if dy < 0.0)
    );
    rt.pointer_up(tx, ty);
    crate::test_support::drive::settle(&mut rt);
    assert_eq!(written_groups(&client), Some(vec![second, first]));
    assert_eq!(client.selected_session(), Some(1));
    assert!(rt.find(&row(8)).unwrap().1 < rt.find(&row(7)).unwrap().1);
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

/// Moving a tab moves the panes stacked in it, and they arrive stacked.
#[test]
fn a_moved_tab_takes_its_stacked_panes() {
    use phux_client_core::layout::Slot;
    let (client, mut desk) = connected();
    let mut doc = ArrangementDoc::single(live(7));
    doc.slots.push(Slot {
        strip: vec![live(7), live(8)],
        default: 0,
        shown: 0,
    });
    install_arrangement(&client, 1, &doc, 1);
    desk.connection.tabs.list = crate::desk::tabs::list(&doc, &[live(7), live(8)]);
    outbound(&client);
    desk.move_sidebar_tab(doc.groups[0].id, key(2));
    let moved: Vec<_> = (outbound(&client).into_iter())
        .filter_map(|frame| match frame {
            FrameKind::Command {
                command: Command::ResourceMoveMany { items, .. },
                ..
            } => Some(items.iter().map(|item| item.resource).collect::<Vec<_>>()),
            _ => None,
        })
        .collect();
    assert_eq!(moved, [vec![resource_key(7), resource_key(8)]]);
    let placed =
        super::super::moves::tab_placement(&client.organization(), &desk.connection.tabs.list[0]);
    assert_eq!(placed.slots, doc.slots);
}

/// A layout write can't lock a tab, so one that moved would arrive unlocked.
/// It stays, whole or by its only pane, and says why.
#[test]
fn a_locked_tab_does_not_move_to_another_session() {
    let (client, mut desk) = connected();
    let mut doc = ArrangementDoc::single(live(7));
    doc.groups[0].locked = true;
    install_arrangement(&client, 1, &doc, 1);
    desk.connection.tabs.list = crate::desk::tabs::list(&doc, &[live(7)]);
    let tabs = desk.connection.tabs.list.clone();
    desk.connection.tabs.by_session.insert(1, tabs);
    outbound(&client);
    desk.move_sidebar_tab(doc.groups[0].id, key(2));
    desk.move_sidebar_resource(7, key(1), key(2));
    let sent = outbound(&client);
    assert!(sent.is_empty(), "{sent:?}");
    assert!(crate::test_support::notice(&desk).contains("Unlock it to move it"));
}
