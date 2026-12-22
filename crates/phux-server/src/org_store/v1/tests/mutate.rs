//! Random edits to stored JSON, and the comparison they feed.

use std::fmt::Debug;

use proptest::prelude::*;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::super::Stored;

/// A type 1.x stored with serde derives of its own.
pub(crate) trait Before: serde::Serialize + DeserializeOwned + PartialEq + Debug {}
impl<T: serde::Serialize + DeserializeOwned + PartialEq + Debug> Before for T {}

fn decode<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    let mut json = serde_json::Deserializer::from_str(text);
    json.disable_recursion_limit();
    T::deserialize(&mut json)
        .and_then(|value| json.end().map(|()| value))
        .map_err(|error| error.to_string())
}

/// Require `text` to read as the same value or the same error through `T`'s
/// own derives and through its row, and that value to be written the same.
pub(crate) fn same_as_before<T>(text: &str) -> Result<(), String>
where
    T: Before + Stored<Row: serde::Serialize + DeserializeOwned>,
{
    let written = |json: serde_json::Result<String>| json.map_err(|error| error.to_string());
    let old = decode::<T>(text);
    let new = decode::<T::Row>(text).map(T::from_row);
    // By text, because a value holding a NaN is not equal to itself; and by
    // `T`'s own JSON, because a secret's debug text does not show it.
    let shown = |read: &Result<T, String>| {
        let read = read.as_ref();
        (
            format!("{read:?}"),
            read.map(|value| written(serde_json::to_string(value))).ok(),
        )
    };
    let (old_shown, new_shown) = (shown(&old), shown(&new));
    if old_shown != new_shown {
        return Err(format!("{text} read as {old_shown:?}, now {new_shown:?}"));
    }
    let Ok(value) = old else { return Ok(()) };
    let (old, new) = (
        serde_json::to_string(&value),
        serde_json::to_string(&value.to_row()),
    );
    let (old, new) = (written(old), written(new));
    if old != new {
        return Err(format!("{text} was written {old:?}, now {new:?}"));
    }
    Ok(())
}

/// One edit: where, what, and with what.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Edit {
    place: u32,
    kind: u32,
    value: u32,
}

impl Edit {
    pub(crate) const fn from_seed(seed: u32) -> Self {
        Self {
            place: seed,
            kind: seed.rotate_left(11),
            value: seed.rotate_left(22),
        }
    }
}

pub(crate) fn edits() -> impl Strategy<Value = Vec<Edit>> {
    let edit =
        any::<(u32, u32, u32)>().prop_map(|(place, kind, value)| Edit { place, kind, value });
    prop::collection::vec(edit, 0..5)
}

/// `samples[at]` after `edits`, which may borrow words from any sample.
pub(crate) fn mutated(samples: &[String], at: usize, edits: &[Edit]) -> String {
    let parse = |text: &String| serde_json::from_str::<Value>(text).unwrap_or_default();
    let mut root = parse(&samples[at]);
    let mut words = Vec::new();
    collect_words(&parse(&samples[(at + 1) % samples.len()]), &mut words);
    collect_words(&root, &mut words);
    let mut cut = None;
    for edit in edits {
        if edit.kind % 16 == 0 {
            cut = Some(edit.place as usize);
            continue;
        }
        let mut place = edit.place as usize % count(&root);
        if let Some(node) = nth(&mut root, &mut place) {
            change(node, *edit, &words);
        }
    }
    let text = root.to_string();
    // Broken text checks that an error still says where.
    match cut {
        Some(cut) => text.chars().take(cut % text.len().max(1)).collect(),
        None => text,
    }
}

/// `text` with each value in turn dropped, emptied or of the wrong type, and
/// each object given a field no image knows, or written as the bare array of
/// its values, whole and cut at each length: chance would miss some.
pub(crate) fn each_edit(text: &str) -> Vec<String> {
    let root: Value = serde_json::from_str(text).unwrap_or_default();
    let mut edited = Vec::new();
    let mut edit = |place: usize, change: &dyn Fn(&mut Value)| {
        let (mut root, mut place) = (root.clone(), place);
        if let Some(node) = nth(&mut root, &mut place) {
            change(node);
            edited.push(root.to_string());
        }
    };
    for place in 0..count(&root) {
        for value in [
            json!(null),
            json!(""),
            json!("\u{1}"),
            json!(-1),
            json!([]),
            json!({}),
        ] {
            edit(place, &|node| *node = value.clone());
        }
        let fields = nth(&mut root.clone(), &mut place.clone())
            .and_then(|node| node.as_object().map(Map::len))
            .unwrap_or_default();
        for at in 0..fields {
            edit(place, &|node| {
                drop(node.as_object_mut().map(|fields| remove(fields, at)));
            });
        }
        if fields > 0 {
            edit(place, &|node| node["a_newer_field"] = json!(1));
            for kept in 0..=fields {
                edit(place, &|node| {
                    let values = node.as_object().map(Map::values);
                    let values = values.into_iter().flatten().take(kept);
                    *node = Value::Array(values.cloned().collect());
                });
            }
        }
    }
    edited
}

/// Every string and key: names of variants and fields among them.
fn collect_words(value: &Value, words: &mut Vec<String>) {
    match value {
        Value::String(text) => words.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|item| collect_words(item, words)),
        Value::Object(fields) => {
            for (name, field) in fields {
                words.push(name.clone());
                collect_words(field, words);
            }
        }
        _ => {}
    }
}

fn count(value: &Value) -> usize {
    1 + match value {
        Value::Array(items) => items.iter().map(count).sum(),
        Value::Object(fields) => fields.values().map(count).sum(),
        _ => 0,
    }
}

/// The `place`th value, depth first.
fn nth<'a>(value: &'a mut Value, place: &mut usize) -> Option<&'a mut Value> {
    if *place == 0 {
        return Some(value);
    }
    *place -= 1;
    match value {
        Value::Array(items) => items.iter_mut().find_map(|item| nth(item, place)),
        Value::Object(fields) => fields.values_mut().find_map(|field| nth(field, place)),
        _ => None,
    }
}

fn change(node: &mut Value, edit: Edit, words: &[String]) {
    let pick = edit.value as usize;
    let word = || {
        words
            .get(pick % words.len().max(1))
            .cloned()
            .unwrap_or_default()
    };
    match (edit.kind % 16, node) {
        // Half the edits keep the type, so the text usually still reads.
        (1..=8, Value::String(text)) => *text = format!("{text}{}", pick % 10),
        (1..=8, Value::Bool(on)) => *on = !*on,
        (1..=8, node @ Value::Number(_)) => *node = number(node.is_f64(), edit.value),
        (1..=4, Value::Array(items)) => {
            if let Some(item) = items.get(pick % items.len().max(1)).cloned() {
                items.push(item);
            }
        }
        (5..=8, Value::Array(items)) => drop(items.pop()),
        (1..=5, Value::Object(fields)) => drop(fields.insert(word(), json!(pick))),
        (6..=8, Value::Object(fields)) => drop(remove(fields, pick)),
        (9, Value::Object(fields)) => {
            if let Some(value) = remove(fields, pick) {
                fields.insert(word(), value);
            }
        }
        (9..=11, node) => *node = json!(word()),
        (12, node) => *node = Value::Null,
        (13, node) => *node = json!({ word(): {} }),
        (14, node) => *node = json!([pick, word()]),
        (_, node) => *node = number(edit.value.is_multiple_of(2), edit.value),
    }
}

fn remove(fields: &mut Map<String, Value>, pick: usize) -> Option<Value> {
    let name = fields.keys().nth(pick % fields.len().max(1))?.clone();
    fields.remove(&name)
}

/// A fraction, or a whole number near a limit some field has.
fn number(fraction: bool, value: u32) -> Value {
    if fraction {
        return json!(f64::from(value) / f64::from(u32::MAX));
    }
    let near = u64::from(value % 3);
    match value % 7 {
        0 => json!(near),
        1 => json!(u64::from(u8::MAX) + near),
        2 => json!(u64::from(u16::MAX) + near),
        3 => json!(u64::from(u32::MAX) + near),
        4 => json!(u64::MAX - near),
        5 => json!(-i64::from(value)),
        _ => json!(value),
    }
}
