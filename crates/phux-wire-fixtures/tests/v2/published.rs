//! What 2.0 said when it was first published, and says ever since.
//!
//! `published.txt` is `frames.txt` of the first published build. A client or a
//! server of that build talks to those of today, so nothing in it may go or
//! mean another thing. A reader passes over a field that it does not know, so
//! what is new has a field of its own.

use serde_json::Value;

use crate::support::spec;

/// The messages of a file, each by its name with its fields.
fn messages(text: &str) -> Vec<(&str, Vec<(&str, &str)>)> {
    let mut all: Vec<(&str, Vec<(&str, &str)>)> = Vec::new();
    for line in text.lines().filter(|line| !line.starts_with('#')) {
        match line.trim_start().split_once(' ') {
            Some(field) if line.starts_with(' ') => all.last_mut().unwrap().1.push(field),
            _ => all.push((line, Vec::new())),
        }
    }
    all
}

/// Whether `new` says all that `old` does.
fn says(new: &Value, old: &Value) -> bool {
    match (new, old) {
        (Value::Object(new), Value::Object(old)) => {
            let mut old = old.iter();
            old.all(|(name, old)| new.get(name).is_some_and(|new| says(new, old)))
        }
        (Value::Array(new), Value::Array(old)) => {
            let mut old = old.iter();
            old.all(|old| new.iter().any(|new| says(new, old)))
        }
        (new, old) => new == old,
    }
}

fn is_same(new: &str, old: &str) -> bool {
    match (serde_json::from_str(new), serde_json::from_str(old)) {
        (Ok(new @ (Value::Object(_) | Value::Array(_))), Ok(old)) => says(&new, &old),
        _ => new == old,
    }
}

#[test]
fn what_was_published_is_still_said_in_the_same_bytes() {
    let today = messages(include_str!("frames.txt"));
    let published = messages(include_str!("published.txt"));
    assert!(published.len() > 100, "{}", published.len());
    for (name, fields) in published {
        let is_there = |id: &str, old: &str| {
            let same = today.iter().filter(|(today, _)| *today == name);
            let mut now = same.flat_map(|(_, fields)| fields);
            now.any(|(now, new)| *now == id && is_same(new, old))
        };
        for (id, old) in fields {
            assert!(is_there(id, old), "{name} {id} was {old}");
        }
    }
}

/// An older reader draws a page at 1, and an older writer says nothing of it.
#[test]
fn how_dense_a_display_is_has_a_field_of_its_own() {
    for (name, sender, id) in [
        ("VIEW_OPEN", "client", 14),
        ("RESIZE", "client", 5),
        ("BLOCK_START", "server, to a creator", 17),
        ("BLOCK_RESIZE", "server, to a creator", 8),
    ] {
        let field = spec(name, sender)
            .fields
            .iter()
            .find(|field| field.id == id);
        let field = field.unwrap();
        assert!(field.name == "scale" && !field.required, "{name}");
    }
}
