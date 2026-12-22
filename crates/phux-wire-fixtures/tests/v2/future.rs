//! What a newer build could add.

use serde_json::{Value, json};

use crate::coverage::Room;

/// Call `check` with `value` changed the way a later build might, once for
/// every place in it: a field more in an object, and another choice for a
/// word or a tagged object.
pub fn each(value: &Value, mut check: impl FnMut(&Value)) {
    let mut paths = Vec::new();
    collect(value, String::new(), &mut paths);
    for path in paths {
        for change in [add_field, change_word, change_tag] {
            let mut changed = value.clone();
            if change(changed.pointer_mut(&path).unwrap()) {
                check(&changed);
            }
        }
    }
}

/// `value` with what a later build could have at `room`: a field more, or
/// another choice, with and without something in it.
pub fn at(value: &Value, room: &Room) -> Vec<Value> {
    let news: &[fn(&mut Value)] = if room.is_choice {
        &[
            |at| *at = json!("a_later_choice"),
            |at| *at = json!({"a_later_choice": news()}),
        ]
    } else {
        &[|at| {
            add_field(at);
        }]
    };
    let all = news.iter().map(|change| {
        let mut changed = value.clone();
        change(changed.pointer_mut(&room.at).unwrap());
        changed
    });
    all.collect()
}

fn collect(value: &Value, path: String, out: &mut Vec<String>) {
    match value {
        Value::Object(fields) => {
            for (name, member) in fields {
                collect(member, format!("{path}/{name}"), out);
            }
        }
        Value::Array(items) => {
            for (n, item) in items.iter().enumerate() {
                collect(item, format!("{path}/{n}"), out);
            }
        }
        _ => {}
    }
    out.push(path);
}

pub fn news() -> Value {
    json!({"deep": [1, {"thing": null, "part": 0.1}]})
}

fn add_field(at: &mut Value) -> bool {
    at.as_object_mut()
        .map(|fields| fields.insert("a_later_field".to_owned(), news()))
        .is_some()
}

fn change_word(at: &mut Value) -> bool {
    let word = at.is_string();
    if word {
        *at = json!("a-later-word");
    }
    word
}

fn change_tag(at: &mut Value) -> bool {
    let tagged = at.as_object().is_some_and(|fields| fields.len() == 1);
    if tagged {
        *at = json!({"a_later_choice": news()});
    }
    tagged
}
