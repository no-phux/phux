//! Questions whose answer is a form.

use phux_client::blocks::Once;
use phux_client_core::blocks::AskForm;
use phux_protocol::v2::Reply;
use serde_json::{Value, json};

use super::{BUILD, Phone};

/// The Inbox, with a question that asks for these fields.
fn asked_for(schema: &Value) -> Phone {
    let mut phone = Phone::showing(BUILD);
    let schema = schema.to_string();
    phone.scene.asks(AskForm::Fields { schema });
    phone.turn();
    let _ = phone.scene.asked();
    phone.tap("phone-inbox");
    phone
}

fn part(phone: &Phone, name: &str) -> String {
    format!("inbox-two-{}-publish-{name}", phone.scene.agent)
}

fn writes(phone: &mut Phone, field: &str, words: &str) {
    phone.tap(&part(phone, &format!("/{field}-text")));
    phone
        .rt
        .key(crate::keys::plain(rune::Key::Text(words.into())));
    phone.turn();
}

/// Tap Send. What went out, if it did.
fn sends(phone: &mut Phone) -> Option<Value> {
    phone.tap(&part(phone, "send"));
    let (once, _) = phone.scene.asked();
    once.into_iter().find_map(|(_, once)| match once {
        Once::Answer {
            reply: Reply::Fields(values),
            ..
        } => Some(serde_json::to_value(values).unwrap()),
        _ => None,
    })
}

fn release() -> Value {
    json!({
        "type": "object",
        "properties": {
            "channel": {
                "type": "string", "title": "Channel",
                "description": "Who gets it first.",
                "oneOf": [
                    {"const": "blood", "title": "Blood"},
                    {"const": "stable", "title": "Stable"},
                ],
            },
            "count": {"type": "integer", "title": "How many computers"},
            "note": {"type": "string", "title": "Note"},
            "sure": {"type": "boolean", "title": "Tell everyone"},
        },
        "required": ["channel", "count"],
    })
}

#[test]
fn a_form_is_filled_in_and_sent_as_data() {
    let mut phone = asked_for(&release());
    phone.picture("form");
    phone.tap(&part(&phone, "/channel-\"blood\""));
    assert_eq!(sends(&mut phone), None, "one that is needed is missing");
    writes(&mut phone, "count", "3");
    phone.picture("form-filled");
    assert_eq!(
        sends(&mut phone),
        Some(json!({"channel": "blood", "count": 3})),
        "what may be left out is left out"
    );
}

#[test]
fn words_where_a_number_goes_are_not_sent() {
    let mut phone = asked_for(&release());
    phone.tap(&part(&phone, "/channel-\"blood\""));
    writes(&mut phone, "count", "many");
    phone.picture("form-wrong");
    assert!(phone.has(&part(&phone, "/count-wrong")));
    assert_eq!(sends(&mut phone), None);
}

#[test]
fn a_form_with_a_field_nobody_can_draw_is_answered_in_its_block() {
    let place = json!({"type": "object", "properties": {"x": {"type": "number"}}});
    let mut phone = asked_for(&json!({"type": "object", "properties": {"place": place}}));
    phone.picture("form-elsewhere");
    assert!(!phone.has(&part(&phone, "send")));
}

#[test]
fn none_of_several_is_an_answer_unless_one_is_needed() {
    let hosts = |least: u64| {
        let of = json!({"type": "string", "enum": ["a", "b"]});
        let hosts = json!({"type": "array", "items": of, "minItems": least});
        json!({"type": "object", "properties": {"hosts": hosts}, "required": ["hosts"]})
    };
    let taken_back = |least| {
        let mut phone = asked_for(&hosts(least));
        for _ in 0..2 {
            phone.tap(&part(&phone, "/hosts-\"a\""));
        }
        sends(&mut phone)
    };
    assert_eq!(taken_back(0), Some(json!({"hosts": []})));
    assert_eq!(taken_back(1), None);
}
