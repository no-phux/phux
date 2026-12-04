//! Reading a call's JSON arguments.

use serde_json::Value;

use crate::host::{ApiError, Args};

/// A required string argument.
pub(super) fn required<'a>(args: &'a Args, name: &str) -> Result<&'a str, ApiError> {
    optional(args, name)?.ok_or_else(|| ApiError::bad_request(format!("{name} is required")))
}

/// An optional string argument; `null` and `""` read as absent.
pub(super) fn optional<'a>(args: &'a Args, name: &str) -> Result<Option<&'a str>, ApiError> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.is_empty() => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        Some(_) => Err(ApiError::bad_request(format!("{name} must be a string"))),
    }
}

/// An optional string argument where `""` is a value, such as a label
/// that an empty string clears.
pub(super) fn text<'a>(args: &'a Args, name: &str) -> Result<Option<&'a str>, ApiError> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        Some(_) => Err(ApiError::bad_request(format!("{name} must be a string"))),
    }
}

/// An optional boolean argument, `false` when absent.
pub(super) fn flag(args: &Args, name: &str) -> Result<bool, ApiError> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(ApiError::bad_request(format!("{name} must be a boolean"))),
    }
}

/// An optional integer argument.
pub(super) fn integer(args: &Args, name: &str) -> Result<Option<i64>, ApiError> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_i64()
            .or_else(|| {
                value
                    .as_f64()
                    .filter(|n| n.fract() == 0.0)
                    .map(float_to_int)
            })
            .map(Some)
            .ok_or_else(|| ApiError::bad_request(format!("{name} must be an integer"))),
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "a whole Lua number; out-of-range saturates"
)]
const fn float_to_int(value: f64) -> i64 {
    value as i64
}

/// A block method's arguments: the call's own, with an `args` table (as
/// `block.method` nests them) merged in.
pub(super) fn flatten(mut args: Args) -> Args {
    if let Some(Value::Object(inner)) = args.remove("args") {
        for (key, value) in inner {
            args.entry(key).or_insert(value);
        }
    }
    args
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn args(value: Value) -> Args {
        match value {
            Value::Object(map) => map,
            _ => Args::new(),
        }
    }

    #[test]
    fn strings_treat_null_and_empty_as_absent_but_text_keeps_empty() {
        let given = args(json!({"a": "x", "b": "", "c": null, "d": 3}));
        assert_eq!(required(&given, "a"), Ok("x"));
        assert_eq!(optional(&given, "b"), Ok(None));
        assert_eq!(text(&given, "b"), Ok(Some("")));
        assert_eq!(optional(&given, "c"), Ok(None));
        assert_eq!(required(&given, "c").unwrap_err().code, "bad_request");
        assert_eq!(optional(&given, "d").unwrap_err().code, "bad_request");
    }

    #[test]
    fn integers_accept_whole_floats() {
        let given = args(json!({"a": 4, "b": 4.0, "c": 4.5}));
        assert_eq!(integer(&given, "a"), Ok(Some(4)));
        assert_eq!(integer(&given, "b"), Ok(Some(4)));
        assert!(integer(&given, "c").is_err());
        assert_eq!(integer(&given, "z"), Ok(None));
    }

    #[test]
    fn nested_block_args_merge_without_overriding() {
        let given = args(json!({"block_id": "block:1", "args": {"data": "x", "block_id": "y"}}));
        let flat = flatten(given);
        assert_eq!(flat["data"], "x");
        assert_eq!(flat["block_id"], "block:1");
        assert!(flat.get("args").is_none());
    }
}
