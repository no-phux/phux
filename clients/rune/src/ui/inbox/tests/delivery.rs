//! Delayed receipts through the real acknowledged-input wire path.
use phux_client_runtime::Client;
use phux_protocol::wire::frame::{AgentEvent, Command, CommandResult, ErrorCode, FrameKind};
use rune::{Key, Runtime};

use super::{Desk, QUESTION, Scene, WORDS, press, settle_layout};
use crate::test_support::assert_no_typing;

pub(super) const DRAFT: &str = "Keep the pairing and run the checks.";
pub(super) const NEXT: &str = "Review the next build first.";

fn ask(rt: &mut Runtime<Desk>, id: &str, suggestions: &[&str]) {
    let client = rt.state.connection.client.as_ref().unwrap().clone();
    let terminal = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    client
        .feed(FrameKind::Event {
            terminal: Some(terminal),
            event: AgentEvent::Asked {
                id: id.into(),
                question: WORDS.into(),
                suggestions: suggestions.iter().map(|word| (*word).to_owned()).collect(),
                elapsed_seconds: None,
                resource: None,
            },
            stamp: None,
        })
        .unwrap();
    poll(rt);
}

fn poll(rt: &mut Runtime<Desk>) {
    rt.update(|d, tx| {
        d.poll(0.0, tx);
    });
    settle_layout(rt);
}

fn type_reply(rt: &mut Runtime<Desk>, words: &str) {
    assert!(rt.accessibility_action("inbox-reply", rune::a11y::Action::Focus, None));
    rt.key(crate::keys::plain(Key::Text(words.into())));
    settle_layout(rt);
}

fn send_touch(
    rt: &mut Runtime<Desk>,
    bridge: &mut crate::desk::native_input::Bridge,
    finish: rune::TouchPhase,
) {
    let before = bridge.snapshot(rt);
    let (x, y) = rt.find("inbox-send").unwrap();
    rt.touch(1, rune::TouchPhase::Started, x, y, 0.1);
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    bridge.reconcile(rt);
    let held = bridge.snapshot(rt);
    assert_eq!(
        held.kind, "field",
        "touch-down must not resign the native editor"
    );
    assert!(held.wanted);
    assert_eq!(held.token, before.token);
    assert!(crate::ui::element(rt, "inbox-reply").focused);
    rt.touch(1, finish, x, y, 0.15);
    settle_layout(rt);
    bridge.reconcile(rt);
    let released = bridge.snapshot(rt);
    assert_eq!(released.kind, "field", "release/cancel keeps the keyboard");
    assert!(released.wanted);
    assert_eq!(released.token, before.token);
}

fn send_accessibility(rt: &Runtime<Desk>) -> rune::rune_json::Value {
    fn find(value: &rune::rune_json::Value) -> Option<&rune::rune_json::Value> {
        match value {
            rune::rune_json::Value::Object(fields)
                if fields.iter().any(|(field, entry)| {
                    field.as_str() == "key" && entry.as_str() == Some("inbox-send")
                }) =>
            {
                Some(value)
            }
            rune::rune_json::Value::Object(fields) => {
                fields.iter().find_map(|(_, entry)| find(entry))
            }
            rune::rune_json::Value::Array(values) => values.iter().find_map(find),
            _ => None,
        }
    }
    find(&rt.accessibility_json()).unwrap().clone()
}

fn assert_send_disabled(rt: &mut Runtime<Desk>, client: &Client) {
    let node = send_accessibility(rt);
    assert!(
        node["states"]
            .as_array()
            .unwrap()
            .iter()
            .any(|state| state == "disabled")
    );
    assert!(node["actions"].is_null());
    let before = (
        rt.state.inbox.answers.len(),
        rt.state.inbox.reply.clone(),
        rt.state.inbox.open,
    );
    // Rune may queue a forced request even though the AX node offers no Click.
    // Its eventual application effect, not queue admission, must be inert.
    let _ = rt.accessibility_action("inbox-send", rune::a11y::Action::Click, None);
    settle_layout(rt);
    assert_eq!(
        (
            rt.state.inbox.answers.len(),
            rt.state.inbox.reply.clone(),
            rt.state.inbox.open
        ),
        before
    );
    assert_no_typing(client);
}

pub(super) fn prepare(rt: &mut Runtime<Desk>, scene: Scene) {
    ask(rt, QUESTION, &super::ANSWERS);
    type_reply(rt, DRAFT);
    let client = rt.state.connection.client.as_ref().unwrap().clone();
    let _ = client.take_outbound();
    rt.key(crate::keys::plain(Key::Enter));
    settle_layout(rt);
    let requests: Vec<_> = client
        .take_outbound()
        .iter()
        .filter_map(|bytes| match FrameKind::decode(bytes).unwrap().0 {
            FrameKind::Command {
                request_id,
                command: Command::ApplyInput { .. },
            } => Some(request_id),
            FrameKind::ResizeTerminal { .. } => None,
            other => panic!("unexpected answer traffic: {other:?}"),
        })
        .collect();
    let [request] = requests.as_slice() else {
        panic!("one acknowledged answer: {requests:?}")
    };
    assert_eq!(rt.state.inbox.answers.len(), 1);
    if matches!(scene, Scene::Sending) {
        return;
    }
    if matches!(scene, Scene::OtherQuestion) {
        ask(rt, "next-review", &[]);
    }
    if matches!(scene, Scene::OtherQuestion | Scene::NewDraft) {
        rt.key(crate::keys::plain(Key::Command('a')));
        type_reply(rt, NEXT);
        assert_eq!(rt.state.inbox.reply.text, NEXT);
    }
    let result = match scene {
        Scene::Refused => CommandResult::Error {
            code: ErrorCode::InvalidCommand,
            message: "The question has changed.".into(),
        },
        Scene::Unknown => CommandResult::Error {
            code: ErrorCode::InputDeliveryUnknown,
            message: "Delivery could not be confirmed.".into(),
        },
        _ => CommandResult::Ok,
    };
    client
        .feed(FrameKind::CommandResult {
            request_id: *request,
            result,
        })
        .unwrap();
    poll(rt);
    assert!(
        rt.state.inbox.answers.is_empty(),
        "receipt ends the pending state"
    );
}

#[test]
fn answer_receipts_retire_only_the_submitted_untouched_draft() {
    for phone in [false, true] {
        for scene in [
            Scene::Delivered,
            Scene::Refused,
            Scene::Unknown,
            Scene::NewDraft,
            Scene::OtherQuestion,
        ] {
            let (client, mut rt) = super::fixture((393, 852), phone, 1.0);
            super::prepare(&mut rt, scene, false);
            let expected = match scene {
                Scene::Delivered => "",
                Scene::NewDraft | Scene::OtherQuestion => NEXT,
                _ => DRAFT,
            };
            assert_eq!(rt.state.inbox.reply.text, expected, "{}", scene.name());
            let notice = crate::test_support::notice(&rt.state);
            match scene {
                Scene::Refused => assert!(notice.starts_with("Answer not sent")),
                Scene::Unknown => assert!(notice.contains("read the pane first")),
                _ => assert!(notice.starts_with("Answer sent")),
            }
            assert_no_typing(&client);
        }
    }
}

/// An empty Send is a named button that does nothing.
fn assert_empty_send_does_nothing(rt: &mut Runtime<Desk>, client: &Client) {
    let button = crate::ui::element(rt, "inbox-send");
    assert_eq!(button.role, "button");
    assert_send_disabled(rt, client);
    press(rt, "inbox-send", rune::TouchPhase::Ended);
    assert!(
        rt.state.inbox.open,
        "an empty Send cannot open the terminal"
    );
    assert!(rt.state.inbox.answers.is_empty());
    assert_no_typing(client);
}

/// The one input request a send sent, and nothing but resizes beside it.
fn one_send(client: &Client) -> u32 {
    let requests: Vec<_> = client
        .take_outbound()
        .iter()
        .filter_map(|bytes| match FrameKind::decode(bytes).unwrap().0 {
            FrameKind::Command {
                request_id,
                command: Command::ApplyInput { .. },
            } => Some(request_id),
            FrameKind::ResizeTerminal { .. } => None,
            other => panic!("unexpected send traffic: {other:?}"),
        })
        .collect();
    let [request] = requests.as_slice() else {
        panic!("one send: {requests:?}")
    };
    *request
}

/// Return while the send is pending neither dismisses nor types.
fn assert_pending_return_stays(rt: &mut Runtime<Desk>, client: &Client) {
    assert_send_disabled(rt, client);
    rt.key(crate::keys::plain(Key::Enter));
    // Rune runs field callbacks on its frame. Deliver this pending key
    // before feeding the later receipt, not after the receipt cleared it.
    settle_layout(rt);
    assert!(
        rt.state.inbox.open,
        "pending Return must not dismiss: {:?}, draft={:?}",
        rt.state.inbox_items(),
        rt.state.inbox.reply.text
    );
    assert_no_typing(client);
}

/// After delivery the native editor's pre-receipt snapshot cannot type.
fn assert_stale_edit_refused(
    rt: &mut Runtime<Desk>,
    client: &Client,
    bridge: &mut crate::desk::native_input::Bridge,
    snapshot: &crate::desk::native_input::Snapshot,
) {
    bridge.reconcile(rt);
    let after = bridge.snapshot(rt);
    assert_eq!(after.kind, "field");
    assert!(after.revision > snapshot.revision);
    assert!(
        !bridge
            .apply(
                rt,
                crate::desk::native_input::Operation {
                    token: snapshot.token,
                    revision: snapshot.revision,
                    action: crate::desk::native_input::Action::Paste {
                        text: "stale".into()
                    },
                }
            )
            .unwrap(),
        "a pre-receipt edit snapshot cannot type after delivery"
    );
    assert!(rt.state.inbox.reply.text.is_empty());
    assert_no_typing(client);
}

#[test]
fn phone_send_is_named_reachable_and_sends_once_without_return() {
    for (size, native) in [
        ((393, 852), false),
        ((320, 568), false),
        ((393, 420), true),
        ((320, 280), true),
    ] {
        let (client, mut rt) = super::fixture(size, true, 1.0);
        rt.state.native = native.then(crate::mobile::Platform::test);
        super::prepare(&mut rt, Scene::Question, false);
        ask(&mut rt, QUESTION, &super::ANSWERS);
        assert_empty_send_does_nothing(&mut rt, &client);
        type_reply(&mut rt, DRAFT);
        super::reveal(&mut rt, "inbox-send");
        assert!(rt.accessibility_json().to_string().contains("Send reply"));
        let mut bridge = crate::desk::native_input::Bridge::default();
        let snapshot = bridge.snapshot(&rt);
        let _ = client.take_outbound();
        send_touch(&mut rt, &mut bridge, rune::TouchPhase::Cancelled);
        assert_no_typing(&client);
        send_touch(&mut rt, &mut bridge, rune::TouchPhase::Ended);
        assert_eq!(rt.state.inbox.answers.len(), 1);
        assert!(
            crate::ui::element(&rt, "inbox-reply").focused,
            "Send keeps editing focus instead of focusing Close"
        );
        if native {
            bridge.reconcile(&mut rt);
            let pending = bridge.snapshot(&rt);
            assert_eq!(pending.kind, "field");
            assert!(pending.wanted);
            assert_eq!(pending.token, snapshot.token);
        }
        let request = one_send(&client);
        assert_pending_return_stays(&mut rt, &client);
        client
            .feed(FrameKind::CommandResult {
                request_id: request,
                result: CommandResult::Ok,
            })
            .unwrap();
        poll(&mut rt);
        assert!(
            rt.state.inbox.reply.text.is_empty(),
            "touch submission clears its own draft"
        );
        assert!(rt.state.inbox.open);
        assert!(crate::test_support::notice(&rt.state).contains("Answer sent"));
        if native {
            assert_stale_edit_refused(&mut rt, &client, &mut bridge, &snapshot);
        }
    }
}

#[test]
fn accessible_send_works_without_taking_the_native_editor() {
    for native in [false, true] {
        let (client, mut rt) = super::fixture((320, 568), true, 1.0);
        rt.state.native = native.then(crate::mobile::Platform::test);
        super::prepare(&mut rt, Scene::Question, false);
        ask(&mut rt, QUESTION, &super::ANSWERS);
        assert_send_disabled(&mut rt, &client);
        type_reply(&mut rt, DRAFT);
        let mut bridge = crate::desk::native_input::Bridge::default();
        let before = bridge.snapshot(&rt);
        let node = send_accessibility(&rt);
        assert_eq!(node["name"], "Send reply");
        assert_eq!(node["role"], "button");
        assert!(node["states"].is_null());
        assert!(
            node["actions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|action| action == "click")
        );
        let _ = client.take_outbound();
        assert!(rt.accessibility_action("inbox-send", rune::a11y::Action::Click, None));
        settle_layout(&mut rt);
        bridge.reconcile(&mut rt);
        let after = bridge.snapshot(&rt);
        assert_eq!(after.kind, "field");
        assert_eq!(after.token, before.token);
        assert!(after.wanted);
        assert_eq!(rt.state.inbox.answers.len(), 1);
        let attempts: Vec<_> = client
            .take_outbound()
            .iter()
            .filter_map(|bytes| match FrameKind::decode(bytes).unwrap().0 {
                FrameKind::Command {
                    command:
                        Command::ApplyInput {
                            terminal_id,
                            events,
                            ..
                        },
                    ..
                } => Some((terminal_id, events)),
                FrameKind::ResizeTerminal { .. } => None,
                other => panic!("unexpected accessible Send traffic: {other:?}"),
            })
            .collect();
        let [(terminal, events)] = attempts.as_slice() else {
            panic!("one accessible Send")
        };
        assert_eq!(
            terminal,
            &rt.state.connection.shown.as_ref().unwrap().resource
        );
        assert!(events.iter().any(|event| matches!(event, phux_protocol::input::InputEvent::Paste(paste) if paste.data == DRAFT.as_bytes())));
        assert_send_disabled(&mut rt, &client);
    }
}

#[test]
fn phone_keyboard_tab_keeps_question_navigation_and_return_answers_that_question() {
    use phux_protocol::ids::ResourceId;
    let replica = crate::test_support::terminal::Replica::new(120, 40, 2);
    let client = replica.client.clone();
    let mut desk = crate::test_support::window();
    desk.phone = Some(crate::desk::phone::Phone::default());
    replica.show(&mut desk);
    desk.connection.topology = client.topology();
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        (393.0, 852.0),
        rune::Env::new(true, 1.0),
    );
    rt.on_key = Some(Desk::key);
    for index in 1..=2 {
        client
            .feed(FrameKind::Event {
                terminal: Some(ResourceId::local(index)),
                event: AgentEvent::Asked {
                    id: format!("question-{index}"),
                    question: format!("Review build {index}?"),
                    suggestions: vec![],
                    elapsed_seconds: None,
                    resource: None,
                },
                stamp: None,
            })
            .unwrap();
    }
    poll(&mut rt);
    rt.update(|d, _| d.toggle_inbox());
    settle_layout(&mut rt);
    let first = rt.state.inbox.picked.clone();
    assert!(rt.accessibility_action("inbox-reply", rune::a11y::Action::Focus, None));
    rt.key(crate::keys::plain(Key::Tab));
    settle_layout(&mut rt);
    assert_ne!(rt.state.inbox.picked, first);
    let Some(crate::inbox::Key::Terminal(target, Some(_))) = rt.state.inbox.picked.clone() else {
        panic!("picked question")
    };
    type_reply(&mut rt, DRAFT);
    let _ = client.take_outbound();
    rt.key(crate::keys::plain(Key::Enter));
    settle_layout(&mut rt);
    let destinations: Vec<_> = client
        .take_outbound()
        .iter()
        .filter_map(|bytes| match FrameKind::decode(bytes).unwrap().0 {
            FrameKind::Command {
                command: Command::ApplyInput { terminal_id, .. },
                ..
            } => Some(terminal_id),
            FrameKind::ResizeTerminal { .. } => None,
            other => panic!("unexpected keyboard traffic: {other:?}"),
        })
        .collect();
    assert_eq!(destinations, [target]);
    assert_eq!(rt.state.inbox.answers.len(), 1);
}

#[test]
fn phone_receipt_confirmation_keeps_the_question_and_editor_in_place() {
    for (size, native) in [((320, 568), false), ((393, 420), true), ((320, 280), true)] {
        let (_, mut rt) = super::fixture(size, true, 1.0);
        rt.state.native = native.then(crate::mobile::Platform::test);
        super::prepare(&mut rt, Scene::Reply, false);
        let before = crate::ui::element(&rt, "inbox-scroll").rect;
        let editor = crate::ui::element(&rt, "inbox-reply").rect;
        rt.update(|d, _| {
            d.say(
                crate::desk::NoticeKind::Info,
                "Answer sent; current draft kept.",
            );
        });
        settle_layout(&mut rt);
        assert_eq!(
            crate::ui::element(&rt, "inbox-scroll").rect,
            before,
            "confirmation does not hide the question"
        );
        assert_eq!(crate::ui::element(&rt, "inbox-reply").rect, editor);
        let status = crate::ui::element(&rt, "inbox-receipt-status");
        assert_eq!(status.role, "status");
        assert_eq!(
            rt.accessibility_json()
                .to_string()
                .matches("Answer sent; current draft kept.")
                .count(),
            1,
            "one polite confirmation, not a duplicate footer"
        );
        assert_eq!(
            status.visible, status.rect,
            "the whole confirmation fits the header"
        );
        let [_, y, _, h] = crate::ui::element(&rt, "inbox-header").rect;
        let (header_bottom, status_bottom) = (y + h, status.rect[1] + status.rect[3]);
        assert!(status_bottom <= header_bottom);
        rt.update(|d, _| {
            d.say(
                crate::desk::NoticeKind::Error,
                "The answer may not have landed; read the pane first.",
            );
        });
        settle_layout(&mut rt);
        assert!(
            crate::ui::element(&rt, "inbox-scroll").rect[3] < before[3],
            "errors retain their full wrapping footer"
        );
    }
}
