//! Answers written with the phone's own keyboard, which has to know the
//! field that it writes into.

use phux_client::blocks::Once;
use phux_client_core::blocks::AskForm;
use phux_protocol::v2::Reply;
use serde_json::json;

use super::{BUILD, Phone};
use crate::desk::native_input::{Action, Bridge, Operation, Snapshot};

/// The Inbox of a phone with a keyboard of its own, with a question in it.
fn asked(form: AskForm) -> (Phone, Bridge) {
    let mut phone = Phone::showing(BUILD);
    phone.does(|desk| desk.native = Some(crate::mobile::Platform::test()));
    phone.scene.asks(form);
    phone.turn();
    let _ = phone.scene.asked();
    phone.tap("phone-inbox");
    (phone, Bridge::default())
}

fn field(phone: &Phone, name: &str) -> String {
    format!("inbox-two-{}-publish-{name}-text", phone.scene.agent)
}

fn keyboard(phone: &mut Phone, bridge: &mut Bridge) -> Snapshot {
    bridge.reconcile(&mut phone.rt);
    bridge.snapshot(&phone.rt)
}

fn does(phone: &mut Phone, bridge: &mut Bridge, action: Action) {
    let now = keyboard(phone, bridge);
    let operation = Operation {
        token: now.token,
        revision: now.revision,
        action,
    };
    assert!(bridge.apply(&mut phone.rt, operation).unwrap());
    phone.turn();
}

fn writes(phone: &mut Phone, bridge: &mut Bridge, words: &str) {
    let write = Action::Replace {
        expected: String::new(),
        text: words.to_owned(),
        anchor: words.len(),
        focus: words.len(),
    };
    does(phone, bridge, write);
}

fn presses(phone: &mut Phone, bridge: &mut Bridge, name: &str) {
    let key = Action::Key {
        name: name.to_owned(),
        ctrl: false,
        alt: false,
        shift: false,
        command: false,
    };
    does(phone, bridge, key);
}

fn sent(phone: &mut Phone) -> Option<Reply> {
    let (once, _) = phone.scene.asked();
    once.into_iter().find_map(|(_, once)| match once {
        Once::Answer { reply, .. } => Some(reply),
        _ => None,
    })
}

#[test]
fn an_answer_is_written_with_the_phones_keyboard_and_sent_with_return() {
    let (mut phone, mut bridge) = asked(AskForm::Text { multiline: false });
    let name = field(&phone, "");
    phone.tap(&name);
    let now = keyboard(&mut phone, &mut bridge);
    assert_eq!((now.kind, now.wanted), ("field", true));
    writes(&mut phone, &mut bridge, "wait for Ana");
    let now = keyboard(&mut phone, &mut bridge);
    assert_eq!((now.kind, &*now.text), ("field", "wait for Ana"));
    presses(&mut phone, &mut bridge, "Enter");
    let reply = sent(&mut phone);
    assert!(
        matches!(&reply, Some(Reply::Text(text)) if text == "wait for Ana"),
        "{reply:?}"
    );
    let now = keyboard(&mut phone, &mut bridge);
    assert_eq!(now.kind, "none", "one on its way takes no more words");
}

#[test]
fn return_makes_a_line_where_there_are_several() {
    let (mut phone, mut bridge) = asked(AskForm::Text { multiline: true });
    let name = field(&phone, "");
    phone.tap(&name);
    assert!(keyboard(&mut phone, &mut bridge).multiline);
    writes(&mut phone, &mut bridge, "one");
    presses(&mut phone, &mut bridge, "Enter");
    assert_eq!(keyboard(&mut phone, &mut bridge).text, "one\n");
    assert!(sent(&mut phone).is_none());
}

#[test]
fn return_does_not_send_a_form_and_leaving_it_gives_the_keyboard_back() {
    let schema = json!({"type": "object", "properties": {
        "name": {"type": "string"}, "note": {"type": "string"},
    }});
    let schema = schema.to_string();
    let (mut phone, mut bridge) = asked(AskForm::Fields { schema });
    let name = field(&phone, "/name");
    phone.tap(&name);
    writes(&mut phone, &mut bridge, "blood");
    presses(&mut phone, &mut bridge, "Enter");
    assert!(sent(&mut phone).is_none());
    phone.tap("inbox-close");
    assert_eq!(keyboard(&mut phone, &mut bridge).kind, "terminal");
    let server = phone.rt.state.server().unwrap();
    assert_eq!(server.answers.written(), None);
}

#[test]
fn the_field_that_is_written_in_stays_above_the_keyboard() {
    let note = |name: &str| (name.to_owned(), json!({"type": "string"}));
    let fields: serde_json::Map<_, _> = ["a", "b", "c", "d", "e", "f"]
        .map(note)
        .into_iter()
        .collect();
    let schema = json!({"type": "object", "properties": fields}).to_string();
    let (mut phone, mut bridge) = asked(AskForm::Fields { schema });
    let name = field(&phone, "/f");
    phone.tap(&name);
    let _ = keyboard(&mut phone, &mut bridge);
    // The keyboard takes the lower part of the screen.
    phone.rt.set_viewport((393.0, 420.0), 2.0);
    phone.turn();
    let (_, y) = phone.rt.find(&name).unwrap();
    assert!(y < 380.0, "{y}");
}
