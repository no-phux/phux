//! Synthetic host control for a prompt the OpenCode endpoint timed out on:
//! the pane restores its exact previous prompt only onto an untouched field,
//! keeps it when a late receipt arrives, then edits and sends it as a normal
//! accepted prompt. Production restore/hear code is not changed here.

use std::sync::mpsc::{Receiver, Sender};

use opencode_kit::client::{Incoming, Write};
use opencode_kit::wire_error::{WireError, WireKind};
use rune::accesskit::Action as Accessibility;
use serde_json::json;
use session_view::composer::ComposerHost;

use super::*;
use crate::desk::native_input::Bridge;

const INITIAL: &str = "investigate the launch back";
const QUESTION: &str = " and what happens after the timeout?";

fn settle(rt: &mut Runtime<Desk>) {
    for _ in 0..8 {
        let t = rt.clock + 0.25;
        rt.update(|d, tx| {
            d.poll(t, tx);
        });
        rt.frame(t);
    }
}

fn timed_out() -> WireError {
    WireError {
        method: "POST",
        path: format!("/api/session/{NATIVE}/prompt"),
        kind: WireKind::TimedOut,
    }
}

fn take_send(writes: &Receiver<Write>) -> (String, String, String) {
    writes
        .try_iter()
        .find_map(|write| match write {
            Write::Send { session, prompt } => Some((
                session,
                prompt.id.expect("an id to tell it by"),
                prompt.text,
            )),
            _ => None,
        })
        .expect("the composer sent a prompt")
}

fn send_count(writes: &Receiver<Write>) -> usize {
    writes
        .try_iter()
        .filter(|write| matches!(write, Write::Send { .. }))
        .count()
}

fn texts(rt: &Runtime<Desk>) -> String {
    rt.elements()
        .into_iter()
        .filter_map(|e| e.text)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Focus the prompt, type `INITIAL`, and send it. Returns the ids of the real
/// `Write::Send` so later stages can name exactly that attempt.
fn focus_and_send_initial(
    rt: &mut Runtime<Desk>,
    bridge: &mut Bridge,
    writes: &Receiver<Write>,
    phone: bool,
) -> (String, String) {
    assert!(rt.accessibility_action(PROMPT_KEY, Accessibility::Focus, None));
    rt.frame(rt.clock + 0.02);
    assert!(
        replace(bridge, rt, INITIAL, INITIAL.len(), INITIAL.len()).unwrap(),
        "phone={phone}"
    );
    assert_eq!(bridge.snapshot(rt).kind, "field");

    rt.update(Desk::composer_send);
    let (session, id, sent_text) = take_send(writes);
    assert_eq!(session, NATIVE, "phone={phone}");
    assert_eq!(sent_text, INITIAL, "phone={phone}");
    assert_eq!(rt.state.composer_edit().text, "", "phone={phone}");
    assert!(rt.state.composer_edit().focused);
    (session, id)
}

/// The exact attempt timed out: its own words return to the untouched field,
/// focused, and the native snapshot follows the edit.
fn failed_attempt_restores_draft(
    rt: &mut Runtime<Desk>,
    bridge: &mut Bridge,
    said: &Sender<Incoming>,
    session: &str,
    id: &str,
    phone: bool,
) {
    said.send(Incoming::SendFailed {
        session: session.to_owned(),
        id: id.to_owned(),
        error: timed_out(),
    })
    .unwrap();
    settle(rt);
    assert_eq!(rt.state.composer_edit().text, INITIAL, "phone={phone}");
    assert!(rt.state.composer_edit().focused);
    let restored = bridge.snapshot(rt);
    assert_eq!(restored.text, INITIAL);
    assert_eq!(restored.kind, "field");
    assert!(restored.wanted);
    assert!(texts(rt).contains("Delivery unconfirmed"), "phone={phone}");
}

/// Late receipts for the timed-out id: the restored words stay put, and
/// nothing is replayed.
fn late_receipts_do_not_replay(
    rt: &mut Runtime<Desk>,
    writes: &Receiver<Write>,
    said: &Sender<Incoming>,
    session: &str,
    id: &str,
    phone: bool,
) {
    said.send(Incoming::Event {
        ty: "session.inbox.enqueued".into(),
        data: json!({"sessionID": session, "inboxID": id}),
    })
    .unwrap();
    said.send(Incoming::PromptAccepted {
        session: session.to_owned(),
        id: id.to_owned(),
    })
    .unwrap();
    settle(rt);
    assert_eq!(rt.state.composer_edit().text, INITIAL, "phone={phone}");
    assert_eq!(send_count(writes), 0, "late receipts never replay");
}

/// Exactly the person's own prompt plus their question, sent on and accepted.
fn append_question_and_accept(
    rt: &mut Runtime<Desk>,
    bridge: &mut Bridge,
    writes: &Receiver<Write>,
    said: &Sender<Incoming>,
    phone: bool,
) {
    let concatenated = format!("{INITIAL}{QUESTION}");
    assert!(
        replace(
            bridge,
            rt,
            &concatenated,
            concatenated.len(),
            concatenated.len(),
        )
        .unwrap()
    );
    assert_eq!(rt.state.composer_edit().text, concatenated);
    rt.update(Desk::composer_send);
    let (sent_session, sent_id, sent_text) = take_send(writes);
    assert_eq!(sent_session, NATIVE);
    assert_eq!(sent_text, concatenated);
    assert_eq!(rt.state.composer_edit().text, "");
    said.send(Incoming::PromptAccepted {
        session: sent_session,
        id: sent_id,
    })
    .unwrap();
    settle(rt);

    let compose = &rt.state.features.opencode.compose;
    assert!(!compose.sending(NATIVE), "phone={phone}");
    assert!(!compose.unconfirmed(NATIVE));
    assert!(!compose.outgoing.contains_key(NATIVE));
    let drawn = texts(rt);
    assert!(!drawn.contains("Delivery unconfirmed"), "{drawn}");
    assert!(!drawn.contains("Not sent:"), "{drawn}");
    assert_eq!(send_count(writes), 0, "no extra Send");
}

/// A normal composer after that: clear it, then send exactly the question
/// draft, with no retained recovery text joining it.
fn next_draft_sends_alone(
    rt: &mut Runtime<Desk>,
    bridge: &mut Bridge,
    writes: &Receiver<Write>,
    said: &Sender<Incoming>,
    session: String,
    phone: bool,
) {
    let next = QUESTION.trim();
    assert!(replace(bridge, rt, "", 0, 0).unwrap());
    assert!(replace(bridge, rt, next, next.len(), next.len()).unwrap());
    rt.update(Desk::composer_send);
    let (_, next_id, next_text) = take_send(writes);
    assert_eq!(next_text, next);
    assert_eq!(rt.state.composer_edit().text, "");
    said.send(Incoming::PromptAccepted {
        session,
        id: next_id,
    })
    .unwrap();
    settle(rt);
    assert!(
        !rt.state.features.opencode.compose.sending(NATIVE),
        "phone={phone}"
    );
    assert_eq!(send_count(writes), 0);
}

#[test]
fn restored_prompt_appends_the_question_and_is_accepted_without_extra_send_or_terminal() {
    for phone in [false, true] {
        let (replica, mut rt, writes, said) = fixture(phone, true);
        let mut bridge = Bridge::default();

        let (session, id) = focus_and_send_initial(&mut rt, &mut bridge, &writes, phone);
        failed_attempt_restores_draft(&mut rt, &mut bridge, &said, &session, &id, phone);
        late_receipts_do_not_replay(&mut rt, &writes, &said, &session, &id, phone);
        append_question_and_accept(&mut rt, &mut bridge, &writes, &said, phone);
        assert!(
            replica.client.take_outbound().is_empty(),
            "phone={phone}: never reaches the terminal"
        );
        next_draft_sends_alone(&mut rt, &mut bridge, &writes, &said, session, phone);
        assert!(
            replica.client.take_outbound().is_empty(),
            "phone={phone}: never reaches the terminal"
        );
    }
}
