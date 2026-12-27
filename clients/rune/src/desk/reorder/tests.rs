//! A tab or session stepped along its order: the write sent, the order shown
//! while it travels, and what is said of it.

use super::*;
use crate::keys::Shortcut;
use crate::wire_fixture::outbound;
use phux_client_core::layout::ArrangementDoc;
use phux_client_runtime::control::{ControlOptions, Status};
use phux_protocol::{
    caps::ServerFeatureExt,
    ids::{
        ArrangementKey, AuthorityId, ResourceId, ResourceKey, ResourceKind, Revision, SessionId,
        WindowId,
    },
    wire::{
        frame::{
            AttachTarget, Command, CommandValue, FrameKind, OrganizationPage, ResourceRecord,
            SessionRecord,
        },
        info::{ResourceInfo, SessionInfo, SessionSnapshot},
    },
};
use rune::Runtime;

fn key(n: u8) -> SessionKey {
    SessionKey::new([n; 16]).unwrap()
}

fn resource_key(n: u8) -> ResourceKey {
    ResourceKey::new([n; 16]).unwrap()
}

fn live(n: u32) -> ResourceId {
    ResourceId::local(n)
}

fn arrangement(n: u8) -> ArrangementKey {
    ArrangementKey::new([n; 16]).unwrap()
}

/// Real protocol/control replicas, with an empty destination and a document sibling.
fn connected() -> (Arc<Client>, Desk) {
    let options = ControlOptions {
        attach: Some(AttachTarget::ByName("source".to_owned())),
        ..ControlOptions::default()
    };
    let features = [ServerFeatureExt::Organization, ServerFeatureExt::SlotTabs];
    let (client, sent) =
        crate::wire_fixture::greeted(options, crate::wire_fixture::caps(&features));
    let attach_id = crate::wire_fixture::attach_id(&sent).unwrap();
    let page = OrganizationPage::new(AuthorityId::new([1; 16]).unwrap(), Revision::new(1), 0)
        .with_sessions(vec![
            SessionRecord::new(key(1), "source", Revision::new(1))
                .with_live(Some(SessionId::new(1)))
                .with_members(2)
                .with_arrangement(Some(arrangement(1))),
            SessionRecord::new(key(2), "empty", Revision::new(1))
                .with_live(Some(SessionId::new(2)))
                .with_arrangement(Some(arrangement(2))),
        ])
        .with_resources(vec![
            ResourceRecord::new(resource_key(7), key(1), Revision::new(1))
                .with_kind(ResourceKind::Terminal)
                .with_live(Some(live(7))),
            ResourceRecord::new(resource_key(8), key(1), Revision::new(1))
                .with_kind(ResourceKind::AccessibilityTree)
                .with_live(Some(live(8))),
        ]);
    crate::wire_fixture::organization(&client, &sent, page);
    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), live(7))
        .with_sessions(vec![
            SessionInfo::new(SessionId::new(1), "source").with_key(Some(key(1))),
            SessionInfo::new(SessionId::new(2), "empty").with_key(Some(key(2))),
        ])
        .with_resources(vec![
            ResourceInfo::new(live(7), WindowId::new(1), 80, 24)
                .with_session(Some(SessionId::new(1))),
        ]);
    crate::wire_fixture::attached(&client, attach_id, snapshot);
    crate::wire_fixture::bootstrap(&client, &live(7), [7, 1], [80, 24], b"shell");
    client.feed(FrameKind::AttachReady { attach_id }).unwrap();
    let mut desk = crate::test_support::window();
    desk.connection.status = Status::Attached;
    desk.connection.client = Some(client.clone());
    desk.connection.topology = client.topology();
    desk.connection.seed_view_sources(&[1; 16], &[]);
    desk.window_laid_out([1100.0, 720.0]);
    let _ = client.take_activity();
    outbound(&client);
    (client, desk)
}

fn install_arrangement(
    client: &Client,
    n: u8,
    document: &phux_client_core::layout::ArrangementDoc,
    revision: u64,
) {
    use phux_client_core::layout::wire::{EntryBinding, HandleMap, to_protocol};
    use phux_protocol::wire::frame::{ArrangementOwner, ArrangementValue};
    let request_id = client
        .with_control(|control| control.fetch_arrangement(arrangement(n)))
        .unwrap();
    let handles = HandleMap::from_pairs([
        (resource_key(7), Some(live(7))),
        (resource_key(8), Some(live(8))),
    ]);
    let value = ArrangementValue::new(
        arrangement(n),
        ArrangementOwner::Session(key(n)),
        Revision::new(revision),
        to_protocol(document, &handles, &EntryBinding::default()).unwrap(),
    );
    crate::wire_fixture::answer(
        client,
        request_id,
        CommandValue::Arrangement(Box::new(value)),
    );
}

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

/// `@n` on screen, without a view, as a focus leaves it: under the intent
/// that chose it in the desk's observed server and epoch.
fn show(desk: &mut Desk, n: u32) {
    let client = desk.connection.client.clone().expect("fixture client");
    let intent = crate::desk::view_intent::ViewIntent::new(
        &client,
        &live(n),
        desk.connection.view_server.clone(),
        desk.connection.view_epoch,
    );
    desk.connection.view_intents.insert(live(n), intent);
    desk.connection.shown = Some(shown_in(n));
}

/// `@n` on screen, without a view.
fn shown_in(n: u32) -> crate::desk::Shown {
    crate::desk::Shown {
        resource: live(n),
        view: None,
    }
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

fn order(desk: &Desk) -> Vec<SessionKey> {
    (desk.ordered_sessions().iter())
        .filter_map(|s| s.key)
        .collect()
}

/// The server's stored order changes to `keys`.
fn echo(client: &Arc<Client>, desk: &mut Desk, keys: &[SessionKey]) {
    client
        .feed(FrameKind::MetadataChanged {
            scope: Scope::Global,
            key: SESSION_ORDER_KEY.to_owned(),
            value: Some(session_order::encode(keys)),
            actor: None,
        })
        .unwrap();
    desk.take_globals(client);
}

/// Connected, watching the order key, with session 2 moved above 1.
fn moved_up() -> (Arc<Client>, Desk) {
    let (client, mut desk) = connected();
    desk.take_globals(&client);
    desk.move_session_by(key(2), -1, &mut rune::Tx::default());
    assert_eq!(order(&desk), vec![key(2), key(1)], "ahead of the server");
    (client, desk)
}

#[test]
fn the_server_s_echo_settles_a_moved_order() {
    let (client, mut desk) = moved_up();
    assert!(desk.connection.reorder.ahead());
    echo(&client, &mut desk, &[key(2), key(1)]);
    assert!(!desk.connection.reorder.ahead(), "the server has it");
    assert_eq!(order(&desk), vec![key(2), key(1)]);
}

#[test]
fn another_order_heard_first_keeps_the_written_one_waiting() {
    let (client, mut desk) = moved_up();
    // Another client's write lands before this one's.
    echo(&client, &mut desk, &[key(1), key(2)]);
    assert!(desk.connection.reorder.ahead());
    assert_eq!(order(&desk), vec![key(2), key(1)]);
}

#[test]
fn a_write_that_never_echoes_gives_way_to_the_server_s_order() {
    let (client, mut desk) = moved_up();
    desk.connection.reorder.age(Duration::from_secs(4));
    assert!(desk.take_globals(&client), "giving up redraws");
    assert!(!desk.connection.reorder.ahead());
    assert_eq!(order(&desk), vec![key(1), key(2)], "the server's again");
}
