//! One conversation, and how it and its people are written for phux.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::NAME;

/// One conversation.
#[derive(Debug, Clone)]
pub(super) struct Talk {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) members: Vec<String>,
    pub(super) said: Vec<Said>,
    pub(super) question: Option<Value>,
    /// Someone closed it in phux: it says no more about it there.
    pub(super) closed: bool,
    /// It is no longer shared with phux.
    pub(super) private: bool,
    /// How phux names it on this connection.
    pub(super) at: Option<Value>,
}

#[derive(Debug, Clone)]
pub(super) struct Said {
    pub(super) by: String,
    pub(super) text: String,
    pub(super) private: bool,
}

impl Talk {
    pub(super) fn say(&mut self, by: &str, text: &str) {
        self.said.push(Said {
            by: by.to_owned(),
            text: text.to_owned(),
            private: text.starts_with("psst"),
        });
    }

    pub(super) fn is_at(&self, at: &Value) -> bool {
        let ours = self.at.as_ref();
        ours.is_some_and(|ours| {
            ["block", "run", "generation"]
                .iter()
                .all(|name| ours[name] == at[name])
        })
    }

    pub(super) fn status(&self) -> Value {
        let activity = if self.question.is_some() {
            "needs_you"
        } else {
            "idle"
        };
        json!({"title": self.name, "activity": activity})
    }

    pub(super) fn save(&self) -> Value {
        let said: Vec<_> = self
            .said
            .iter()
            .map(|said| json!([said.by, said.text]))
            .collect();
        json!({
            "id": self.id, "name": self.name, "members": self.members, "said": said,
            "question": self.question, "closed": self.closed, "private": self.private,
        })
    }

    pub(super) fn load(json: &Value) -> Self {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
        let mut talk = Self {
            id: text(&json["id"]),
            name: text(&json["name"]),
            members: list(&json["members"]).iter().map(text).collect(),
            said: Vec::new(),
            question: Some(json["question"].clone()).filter(|ask| !ask.is_null()),
            closed: json["closed"] == true,
            private: json["private"] == true,
            at: None,
        };
        for said in list(&json["said"]) {
            talk.say(&text(&said[0]), &text(&said[1]));
        }
        talk
    }
}

/// `more` about the run `at` names.
pub(super) fn about(at: &Value, what: &str, more: Value) -> Value {
    let mut message = json!({
        "type": what,
        "block": at["block"],
        "run": at["run"],
        "generation": at["generation"],
    });
    if let (Value::Object(message), Value::Object(more)) = (&mut message, more) {
        message.extend(more);
    }
    message
}

pub(super) fn person(id: &str) -> Value {
    let kind = if id == "helper" { "agent" } else { "person" };
    json!({
        "party": {"outside": {"creator": NAME, "id": id, "kind": kind}},
        "label": id,
    })
}

pub(super) fn text(text: &str) -> Value {
    json!({"format": "text/plain", "bytes": STANDARD.encode(text)})
}

pub(super) fn question(n: usize, words: &str) -> Value {
    json!({
        "id": format!("q-{n}"),
        "revision": 1,
        "title": words,
        "form": {"choice": {
            "options": [
                {"id": "friday", "label": "Friday"},
                {"id": "monday", "label": "Monday"},
            ],
            "many": false,
            "custom": false,
        }},
        "open_in": "https://campfire.acme.example/q",
        "answerable": true,
        "answer_by": "person",
        "exact": true,
    })
}
