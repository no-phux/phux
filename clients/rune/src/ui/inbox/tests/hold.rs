//! Take back an answer: a held answer sends nothing until its time is up,
//! and Undo (or Esc) leaves the server untouched.

use phux_client_runtime::Client;
use phux_protocol::ids::ApprovalId;
use phux_protocol::wire::frame::{AgentEvent, Command, FrameKind};
use rune::{Key, Runtime};

use super::{ANSWERS, APPROVAL_ID, Desk, QUESTION, Scene, WORDS, fixture, prepare};
use crate::test_support::drive::{press, press_visible, reveal, settle_layout};

/// The answers and decisions the client queued since the last look.
fn sent(client: &Client) -> usize {
    let decide = ApprovalId::parse(APPROVAL_ID).unwrap().decide_key();
    client
        .take_outbound()
        .iter()
        .filter(|bytes| match FrameKind::decode(bytes).unwrap().0 {
            FrameKind::Command {
                command: Command::ApplyInput { .. },
                ..
            } => true,
            FrameKind::SetMetadata { key, .. } => key == decide,
            _ => false,
        })
        .count()
}

fn at(rt: &mut Runtime<Desk>, clock: f64) {
    rt.update(|d, tx| {
        d.poll(clock, tx);
    });
    settle_layout(rt);
}

/// `scene` showing a question the runtime knows, holding answers 1.5 s.
fn held_fixture(phone: bool, scene: Scene) -> (std::sync::Arc<Client>, Runtime<Desk>, String) {
    let (client, mut rt) = fixture((393, 852), phone, 1.0);
    rt.state.file.answer_hold_ms = Some(1500);
    prepare(&mut rt, scene, false);
    let terminal = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    client
        .feed(FrameKind::Event {
            terminal: Some(terminal.clone()),
            event: AgentEvent::Asked {
                id: QUESTION.into(),
                question: WORDS.into(),
                suggestions: ANSWERS.iter().map(|word| (*word).to_owned()).collect(),
                elapsed_seconds: None,
                resource: None,
            },
            stamp: None,
        })
        .unwrap();
    at(&mut rt, 0.0);
    let _ = client.take_outbound();
    let chip = format!("chip-{terminal}-{}", ANSWERS[0]);
    (client, rt, chip)
}

/// A phone's whole touch target, or a desktop's control, pressed.
fn press_key(rt: &mut Runtime<Desk>, key: &str) {
    if rt.state.phone.is_some() {
        reveal(rt, key);
        return press(rt, key, rune::TouchPhase::Ended);
    }
    rt.update(|_, tx| tx.scroll_into_view(key));
    settle_layout(rt);
    press_visible(rt, key, rune::TouchPhase::Ended);
}

#[test]
fn a_held_answer_counts_down_then_sends_once() {
    for (phone, scene) in [
        (false, Scene::Question),
        (true, Scene::Question),
        (true, Scene::Inline),
    ] {
        let (client, mut rt, chip) = held_fixture(phone, scene);
        press_key(&mut rt, &chip);
        assert_eq!(sent(&client), 0, "nothing leaves while held");
        let line = crate::ui::element(&rt, "answer-held");
        assert_eq!(line.role, "status");
        assert!(rt.find("answer-undo").is_some());
        let counting = |rt: &Runtime<Desk>| {
            rt.elements()
                .iter()
                .find_map(|e| e.text.clone().filter(|t| t.starts_with("Sending '")))
        };
        assert_eq!(
            counting(&rt).as_deref(),
            Some("Sending 'Run the native checks' in 1.5 s")
        );
        at(&mut rt, 1.0);
        assert_eq!(sent(&client), 0, "still held at 1 s");
        assert!(counting(&rt).unwrap().ends_with("in 0.5 s"));
        at(&mut rt, 1.5);
        assert_eq!(sent(&client), 1, "sent once its time is up");
        assert!(rt.state.inbox.held.is_none());
        assert!(rt.find("answer-held").is_none());
        assert_eq!(rt.state.inbox.answers.len(), 1, "a receipt is awaited");
        at(&mut rt, 5.0);
        assert_eq!(sent(&client), 0, "never twice");
    }
}

#[test]
fn undo_and_esc_leave_the_server_untouched() {
    for phone in [false, true] {
        let (client, mut rt, chip) = held_fixture(phone, Scene::Question);
        press_key(&mut rt, &chip);
        press_key(&mut rt, "answer-undo");
        assert!(rt.state.inbox.held.is_none());
        at(&mut rt, 5.0);
        assert_eq!(sent(&client), 0, "an undone answer never leaves");
        assert!(rt.state.inbox.answers.is_empty());
        assert!(rt.state.inbox.open, "Undo keeps the Inbox open");
    }
    let (client, mut rt, chip) = held_fixture(false, Scene::Question);
    press_key(&mut rt, &chip);
    rt.key(crate::keys::plain(Key::Escape));
    settle_layout(&mut rt);
    assert!(rt.state.inbox.held.is_none());
    assert!(rt.state.inbox.open, "Esc undoes before it closes");
    at(&mut rt, 5.0);
    assert_eq!(sent(&client), 0);
}

#[test]
fn a_second_answer_replaces_a_held_one_and_decisions_hold_too() {
    let (client, mut rt, chip) = held_fixture(true, Scene::Approval);
    let terminal = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    press_key(&mut rt, &chip);
    // A mis-tap corrected: the same question's newer answer replaces it.
    press_key(&mut rt, &format!("chip-{terminal}-Wait"));
    // Another item's answer sends the waiting one now and is held itself.
    press_key(&mut rt, &format!("decide-Deny-{APPROVAL_ID}"));
    assert_eq!(sent(&client), 1, "only the corrected reply went");
    assert!(matches!(
        rt.state.inbox.held.as_ref().map(|h| &h.send),
        Some(crate::desk::HeldSend::Decide { .. })
    ));
    assert!(rt.find("answer-held").is_some());
    at(&mut rt, 2.0);
    assert_eq!(sent(&client), 1, "the decision followed");
}

#[test]
fn zero_turns_the_hold_off() {
    let (client, mut rt, chip) = held_fixture(false, Scene::Question);
    rt.state.file.answer_hold_ms = Some(0);
    press_key(&mut rt, &chip);
    assert_eq!(sent(&client), 1);
    assert!(rt.state.inbox.held.is_none());
}
