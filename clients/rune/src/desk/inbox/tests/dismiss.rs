use phux_protocol::wire::frame::{FrameKind, RESOURCE_UNSEEN_KEY, Scope};

use super::*;
use crate::activity::Mark;

fn shown(desk: &Desk) -> ResourceId {
    let shown = desk.connection.shown.as_ref();
    shown.map_or_else(|| panic!("a pane is shown"), |s| s.resource.clone())
}

fn ask(desk: &mut Desk, id: &str) {
    let terminal = shown(desk);
    desk.activities.apply(
        &Event::AgentAsked {
            terminal_id: terminal,
            question_id: id.into(),
            text: "Run checks?".into(),
            suggestions: vec![],
            waiting_seconds: None,
            resource: None,
        },
        &[],
    );
}

fn finish(desk: &mut Desk) {
    let terminal = shown(desk);
    desk.activities.apply(
        &Event::AgentMetadata {
            terminal_id: terminal,
            value: Some(br#"{"name":"claude","state":"done"}"#.to_vec()),
        },
        &[],
    );
}

fn unseen_deletes(client: &Client) -> Vec<ResourceId> {
    (crate::wire_fixture::outbound(client).into_iter())
        .filter_map(|frame| match frame {
            FrameKind::DeleteMetadata {
                scope: Scope::Resource(pane),
                key,
                ..
            } if key == RESOURCE_UNSEEN_KEY => Some(pane),
            _ => None,
        })
        .collect()
}

#[test]
fn a_cleared_question_stays_away_until_the_agent_asks_another() {
    let (_client, mut rt) = crate::test_support::input_fixture();
    rt.state.connection.topology = rt
        .state
        .connection
        .client
        .as_ref()
        .and_then(|c| c.topology());
    let desk = &mut rt.state;
    ask(desk, "first");
    let items = desk.inbox_items();
    assert_eq!(items.len(), 1, "the question waits");
    let key = items[0].key();
    assert!(desk.dismiss_item(&key));
    assert!(desk.inbox_items().is_empty(), "cleared without a visit");
    assert!(desk.item_dismissed(&key));
    assert!(!desk.dismiss_item(&key), "already cleared");
    ask(desk, "second");
    assert_eq!(desk.inbox_items().len(), 1, "a new question shows again");
}

#[test]
fn clearing_a_finish_sees_it_here_and_on_its_server() {
    let (client, mut rt) = crate::test_support::input_fixture();
    rt.state.connection.topology = client.topology();
    let _ = crate::wire_fixture::outbound(&client);
    let desk = &mut rt.state;
    finish(desk);
    let terminal = shown(desk);
    assert_eq!(desk.activities.mark(&terminal), Mark::Done);
    assert!(desk.dismiss_all());
    assert!(desk.inbox_items().is_empty());
    assert_eq!(
        desk.activities.mark(&terminal),
        Mark::Idle,
        "seen, not hidden"
    );
    assert!(!desk.item_dismissed(&ItemKey::Terminal(terminal.clone(), None)));
    assert_eq!(unseen_deletes(&client), [terminal]);
    assert!(!desk.can_dismiss_any());
}

#[test]
fn the_deny_chord_clears_a_picked_question() {
    let (_client, mut rt) = crate::test_support::input_fixture();
    rt.state.connection.topology = rt
        .state
        .connection
        .client
        .as_ref()
        .and_then(|c| c.topology());
    rt.update(|d, _| {
        ask(d, "first");
        d.toggle_inbox();
    });
    let mods = Mods {
        cmd: true,
        shift: !cfg!(any(target_os = "macos", target_os = "ios")),
        ..Mods::default()
    };
    rt.update(|d, tx| {
        let event = KeyEvent {
            key: Key::Backspace,
            mods,
        };
        d.inbox.reply.insert("half an answer");
        assert!(!d.inbox_key(&event, tx), "a draft keeps the chord");
        assert_eq!(d.inbox_items().len(), 1);
        d.inbox.reply.clear();
        assert!(d.inbox_key(&event, tx));
    });
    assert!(rt.state.inbox_items().is_empty());
}

#[test]
fn a_held_action_is_never_cleared() {
    let mut desk = crate::test_support::window();
    let key = ItemKey::Approval("a1".into());
    assert!(!desk.dismiss_item(&key));
    assert!(!desk.item_dismissed(&key));
}
