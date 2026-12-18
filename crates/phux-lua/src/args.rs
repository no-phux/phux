//! Action arguments: declarations, checking, and typing `KEY=VALUE` pairs.
//!
//! `rex.action{ args = { file = "string", ratio = "number?" } }` declares
//! types by name; a table with a `type` key is a JSON Schema used as written.
//! Both become a schema here, and a small checker covers what Rex actions
//! use: required properties, `additionalProperties`, types, and `enum`.

use serde_json::{Map, Value, json};

const TYPES: &[&str] = &[
    "string", "number", "integer", "boolean", "object", "array", "any",
];

/// Turns an action's `args` declaration into a JSON Schema.
///
/// # Errors
///
/// When a type name is unknown.
pub fn schema(declared: &Value) -> Result<Value, String> {
    let Value::Object(map) = declared else {
        return Err("args must be a table of argument types or a JSON Schema".to_owned());
    };
    if map.contains_key("type") {
        return Ok(declared.clone());
    }
    let mut properties = Map::new();
    let mut required = Vec::new();
    for (name, kind) in map {
        let Value::String(kind) = kind else {
            return Err(format!("argument {name:?} must name a type"));
        };
        let (kind, optional) = kind
            .strip_suffix('?')
            .map_or((kind.as_str(), false), |k| (k, true));
        if !TYPES.contains(&kind) {
            return Err(format!(
                "argument {name:?} has unknown type {kind:?}; use one of {}",
                TYPES.join(", ")
            ));
        }
        let property = if kind == "any" {
            json!({})
        } else {
            json!({ "type": kind })
        };
        properties.insert(name.clone(), property);
        if !optional {
            required.push(Value::String(name.clone()));
        }
    }
    Ok(json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    }))
}

/// Names the arguments a schema takes, optional ones with `?`.
#[must_use]
pub fn describe(schema: &Value) -> String {
    let required = required(schema);
    let mut names: Vec<String> = properties(schema).map_or_default(|p| {
        p.keys()
            .map(|k| {
                if required.contains(&k.as_str()) {
                    k.clone()
                } else {
                    format!("{k}?")
                }
            })
            .collect()
    });
    names.sort();
    names.join(", ")
}

fn properties(schema: &Value) -> Option<&Map<String, Value>> {
    schema.get("properties").and_then(Value::as_object)
}

fn required(schema: &Value) -> Vec<&str> {
    schema
        .get("required")
        .and_then(Value::as_array)
        .map_or_default(|r| r.iter().filter_map(Value::as_str).collect())
}

/// Checks arguments against a schema.
///
/// # Errors
///
/// A sentence naming the first mistake.
pub fn check(schema: &Value, args: &Map<String, Value>) -> Result<(), String> {
    for name in required(schema) {
        if !args.contains_key(name) {
            return Err(format!(
                "missing argument {name:?}; the action takes {}",
                describe(schema)
            ));
        }
    }
    let props = properties(schema);
    let closed = schema.get("additionalProperties") == Some(&Value::Bool(false));
    for (name, value) in args {
        match props.and_then(|p| p.get(name)) {
            Some(property) => check_value(name, property, value)?,
            None if closed => {
                return Err(format!(
                    "no argument named {name:?}; the action takes {}",
                    describe(schema)
                ));
            }
            None => {}
        }
    }
    Ok(())
}

fn check_value(name: &str, property: &Value, value: &Value) -> Result<(), String> {
    if let Some(kind) = property.get("type").and_then(Value::as_str)
        && !has_type(kind, value)
    {
        return Err(format!("argument {name:?} must have type {kind}"));
    }
    if let Some(allowed) = property.get("enum").and_then(Value::as_array)
        && !allowed.contains(value)
    {
        let words: Vec<String> = allowed.iter().map(ToString::to_string).collect();
        return Err(format!(
            "argument {name:?} must be one of {}",
            words.join(", ")
        ));
    }
    if let (Some(min), Some(n)) = (
        property.get("minimum").and_then(Value::as_f64),
        value.as_f64(),
    ) && n < min
    {
        return Err(format!("argument {name:?} must be at least {min}"));
    }
    Ok(())
}

fn has_type(kind: &str, value: &Value) -> bool {
    match kind {
        "string" => value.is_string(),
        "number" => value.is_number(),
        "integer" => value.as_f64().is_some_and(|n| n.fract() == 0.0),
        "boolean" => value.is_boolean(),
        // A Lua table can't tell an empty object from an empty array.
        "object" => value.is_object() || value.as_array().is_some_and(Vec::is_empty),
        "array" => value.is_array() || value.as_object().is_some_and(Map::is_empty),
        _ => true,
    }
}

/// Types the value of a `KEY=VALUE` pair by the schema, or by how it is
/// written when the schema doesn't say: `n=2` is a number, `x=hi` a string.
#[must_use]
pub fn coerce(schema: Option<&Value>, key: &str, text: &str) -> Value {
    let kind = schema
        .and_then(properties)
        .and_then(|p| p.get(key))
        .and_then(|p| p.get("type"))
        .and_then(Value::as_str);
    match kind {
        Some("string") => Value::String(text.to_owned()),
        Some(_) => serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_owned())),
        None => match serde_json::from_str::<Value>(text) {
            Ok(v @ (Value::Number(_) | Value::Bool(_))) => v,
            _ => Value::String(text.to_owned()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_names_become_a_closed_schema() {
        let empty = Map::new();
        let s = schema(&json!({"file": "string", "ratio": "number?"})).unwrap_or_default();
        assert_eq!(describe(&s), "file, ratio?");
        let ok = json!({"file": "a.log"});
        assert!(check(&s, ok.as_object().unwrap_or(&empty)).is_ok());
        let bogus = json!({"file": "a", "bogus": 1});
        assert_eq!(
            check(&s, bogus.as_object().unwrap_or(&empty)),
            Err("no argument named \"bogus\"; the action takes file, ratio?".to_owned())
        );
        let missing = json!({});
        assert!(check(&s, missing.as_object().unwrap_or(&empty)).is_err());
    }

    #[test]
    fn a_fraction_is_not_an_integer() {
        assert_eq!(
            check_value("count", &json!({"type": "integer"}), &json!(1.5)),
            Err("argument \"count\" must have type integer".to_owned())
        );
    }

    #[test]
    fn schemas_check_enums() {
        let empty = Map::new();
        let s = json!({"type": "object", "required": ["direction"], "properties": {
            "direction": {"type": "string", "enum": ["left", "right"]}}});
        let bad = json!({"direction": "sideways"});
        assert!(check(&s, bad.as_object().unwrap_or(&empty)).is_err());
    }

    #[test]
    fn pairs_are_typed() {
        let s = schema(&json!({"n": "string"})).ok();
        assert_eq!(coerce(s.as_ref(), "n", "2"), json!("2"));
        assert_eq!(coerce(None, "n", "2"), json!(2));
        assert_eq!(coerce(None, "name", "x"), json!("x"));
    }
}
