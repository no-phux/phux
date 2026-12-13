//! Synthetic host control for a prompt the OpenCode endpoint timed out on:
//! the pane restores its exact previous prompt only onto an untouched field,
//! keeps it when a late receipt arrives, then edits and sends it as a normal
//! accepted prompt. Production restore/hear code is not changed here.

use std::sync::mpsc::Receiver;

use opencode_kit::client::{Incoming, Write};
use opencode_kit::wire_error::{WireError, WireKind};
use rune::accesskit::Action as Accessibility;
use serde_json::json;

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

#[test]
fn restored_prompt_appends_the_question_and_is_accepted_without_extra_send_or_terminal() {
    for phone in [false, true] {
        let (replica, mut rt, writes, said) = fixture(phone, true);
        assert!(rt.accessibility_action(PROMPT_KEY, Accessibility::Focus, None));
        rt.frame(rt.clock + 0.02);
        let mut bridge = Bridge::default();
        assert!(
            replace(&mut bridge, &mut rt, INITIAL, INITIAL.len(), INITIAL.len()).unwrap(),
            "phone={phone}"
        );
        assert_eq!(bridge.snapshot(&rt).kind, "field");

        rt.update(|d, tx| d.composer_send(tx));
        let (session, id, sent_text) = take_send(&writes);
        assert_eq!(session, NATIVE, "phone={phone}");
        assert_eq!(sent_text, INITIAL, "phone={phone}");
        assert_eq!(rt.state.composer_edit().text, "", "phone={phone}");
        assert!(rt.state.composer_edit().focused);

        // The exact attempt timed out: its own words return to the untouched
        // field, focused, and the native snapshot follows the edit.
        said.send(Incoming::SendFailed {
            session: session.clone(),
            id: id.clone(),
            error: timed_out(),
        })
        .unwrap();
        settle(&mut rt);
        assert_eq!(rt.state.composer_edit().text, INITIAL, "phone={phone}");
        assert!(rt.state.composer_edit().focused);
        let restored = bridge.snapshot(&rt);
        assert_eq!(restored.text, INITIAL);
        assert_eq!(restored.kind, "field");
        assert!(restored.wanted);
        assert!(
            texts(&rt).contains("Delivery unconfirmed"),
            "phone={phone}"
        );

        // Late receipts for the timed-out id: the restored words stay put,
        // and nothing is replayed.
        said.send(Incoming::Event {
            ty: "session.inbox.enqueued".into(),
            data: json!({"sessionID": session, "inboxID": id}),
        })
        .unwrap();
        said.send(Incoming::PromptAccepted {
            session: session.clone(),
            id: id.clone(),
        })
        .unwrap();
        settle(&mut rt);
        assert_eq!(rt.state.composer_edit().text, INITIAL, "phone={phone}");
        assert_eq!(send_count(&writes), 0, "late receipts never replay");

        // Exactly the person's own prompt plus their question, sent on.
        let concatenated = format!("{INITIAL}{QUESTION}");
        assert!(
            replace(
                &mut bridge,
                &mut rt,
                &concatenated,
                concatenated.len(),
                concatenated.len(),
            )
            .unwrap()
        );
        assert_eq!(rt.state.composer_edit().text, concatenated);
        rt.update(|d, tx| d.composer_send(tx));
        let (sent_session, sent_id, sent_text) = take_send(&writes);
        assert_eq!(sent_session, NATIVE);
        assert_eq!(sent_text, concatenated);
        assert_eq!(rt.state.composer_edit().text, "");
        said.send(Incoming::PromptAccepted {
            session: sent_session,
            id: sent_id,
        })
        .unwrap();
        settle(&mut rt);

        let compose = &rt.state.features.opencode.compose;
        assert!(!compose.sending(NATIVE), "phone={phone}");
        assert!(!compose.unconfirmed(NATIVE));
        assert!(compose.outgoing.get(NATIVE).is_none());
        let drawn = texts(&rt);
        assert!(!drawn.contains("Delivery unconfirmed"), "{drawn}");
        assert!(!drawn.contains("Not sent:"), "{drawn}");
        assert_eq!(send_count(&writes), 0, "no extra Send");
        assert!(
            replica.client.take_outbound().is_empty(),
            "phone={phone}: never reaches the terminal"
        );

        // A normal composer after that: clear it, then send exactly the
        // question draft, with no retained recovery text joining it.
        let next = QUESTION.trim();
        assert!(replace(&mut bridge, &mut rt, "", 0, 0).unwrap());
        assert!(
            replace(&mut bridge, &mut rt, next, next.len(), next.len()).unwrap()
        );
        rt.update(|d, tx| d.composer_send(tx));
        let (_, next_id, next_text) = take_send(&writes);
        assert_eq!(next_text, next);
        assert_eq!(rt.state.composer_edit().text, "");
        said.send(Incoming::PromptAccepted {
            session,
            id: next_id,
        })
        .unwrap();
        settle(&mut rt);
        assert!(
            !rt.state.features.opencode.compose.sending(NATIVE),
            "phone={phone}"
        );
        assert_eq!(send_count(&writes), 0);
        assert!(
            replica.client.take_outbound().is_empty(),
            "phone={phone}: never reaches the terminal"
        );
    }
}
