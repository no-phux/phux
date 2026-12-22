//! Every field and choice of every record is in a sample. The other tests
//! only prove something about what the samples hold.

use std::collections::BTreeSet;

use phux_wire_fixtures::v2::records;
use serde_json::{Map, Value};

use crate::schema;

/// The parts of the schema a sample has gone through, by address.
struct Walk<'a> {
    defs: &'a Map<String, Value>,
    seen: BTreeSet<usize>,
}

fn address(node: &Value) -> usize {
    std::ptr::from_ref(node) as usize
}

fn list<'a>(node: &'a Value, key: &str) -> &'a [Value] {
    node.get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn choices(node: &Value) -> impl Iterator<Item = &Value> {
    list(node, "anyOf").iter().chain(list(node, "oneOf"))
}

fn is_type(node: &Value, value: &Value) -> bool {
    let is = |name: &Value| match name.as_str().unwrap() {
        "null" => value.is_null(),
        "string" => value.is_string(),
        "object" => value.is_object(),
        "array" => value.is_array(),
        "boolean" => value.is_boolean(),
        "integer" | "number" => value.is_number(),
        other => panic!("{other}"),
    };
    match node.get("type") {
        None => true,
        Some(Value::Array(types)) => types.iter().any(is),
        Some(one) => is(one),
    }
}

impl<'a> Walk<'a> {
    fn target(&self, node: &'a Value) -> &'a Value {
        let name = node.get("$ref").and_then(Value::as_str);
        name.map_or(node, |name| &self.defs[name.trim_start_matches("#/$defs/")])
    }

    /// Whether `value` has the form of `node`.
    fn fits(&self, node: &'a Value, value: &Value) -> bool {
        let node = self.target(node);
        if choices(node).next().is_some() {
            return choices(node).any(|choice| self.fits(choice, value));
        }
        if let Some(only) = node.get("const") {
            return only == value;
        }
        if !list(node, "enum").is_empty() {
            return list(node, "enum").contains(value);
        }
        let named = |name: &Value| value.get(name.as_str().unwrap()).is_some();
        list(node, "required").iter().all(named) && is_type(node, value)
    }

    fn walk(&mut self, node: &'a Value, value: &Value) {
        let node = self.target(node);
        for choice in choices(node) {
            if self.fits(choice, value) {
                self.seen.insert(address(choice));
                self.walk(choice, value);
            }
        }
        for choice in list(node, "enum").iter().filter(|choice| *choice == value) {
            self.seen.insert(address(choice));
        }
        let properties = node.get("properties").and_then(Value::as_object);
        for (name, property) in properties.into_iter().flatten() {
            // An empty value shows nothing about what is inside.
            if let Some(value) = value.get(name).filter(|value| !value.is_null()) {
                self.seen.insert(address(property));
                self.walk(property, value);
            }
        }
        if let (Some(items), Value::Array(values)) = (node.get("items"), value) {
            for value in values {
                self.walk(items, value);
            }
        }
    }

    /// Everything a sample has not gone through.
    fn missed(&self, path: &str, node: &Value, out: &mut Vec<String>) {
        let mut check = |part: &Value, path: String| {
            if !self.seen.contains(&address(part)) {
                out.push(path.clone());
            }
            path
        };
        let mut inside = Vec::new();
        for (n, choice) in choices(node).enumerate() {
            // The other half of an `Option`.
            if choice.get("type").is_some_and(|name| name == "null") {
                continue;
            }
            inside.push((check(choice, format!("{path}|{n}")), choice));
        }
        for choice in list(node, "enum") {
            check(choice, format!("{path}={choice}"));
        }
        let properties = node.get("properties").and_then(Value::as_object);
        for (name, property) in properties.into_iter().flatten() {
            inside.push((check(property, format!("{path}.{name}")), property));
        }
        if let Some(items) = node.get("items") {
            inside.push((format!("{path}[]"), items));
        }
        for (path, node) in inside {
            self.missed(&path, node, out);
        }
    }
}

#[test]
fn every_field_and_choice_of_every_record_is_sampled() {
    let defs = schema::records();
    let mut walk = Walk {
        defs: &defs,
        seen: BTreeSet::new(),
    };
    for (name, samples) in records() {
        for sample in &samples {
            walk.walk(&defs[name], sample);
        }
    }
    let mut missed = Vec::new();
    for (name, def) in &defs {
        walk.missed(name, def, &mut missed);
    }
    assert!(missed.is_empty(), "no sample has {missed:#?}");
}
