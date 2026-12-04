//! Lua values to and from JSON, by Rex's rules.
//!
//! A table whose keys are exactly `1..=n` becomes an array; any other table,
//! the empty one included, becomes an object. A whole number becomes a JSON
//! integer. JSON `null` becomes `nil`, and a `null` inside an array is dropped.

use mlua::{Lua, Table, Value as LuaValue};
use serde_json::{Map, Number, Value};

/// Why a Lua value has no JSON form.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JsonError {
    /// A function, userdata, thread, or light userdata.
    #[error("a {0} can't be encoded")]
    Unsupported(&'static str),
    /// A table that contains itself.
    #[error("a table that contains itself can't be encoded")]
    Cycle,
    /// NaN or an infinity.
    #[error("{0} can't be encoded")]
    NotFinite(String),
    /// A table key that is neither a string nor a number.
    #[error("a table key must be a string or a number, not a {0}")]
    Key(&'static str),
}

/// Converts a Lua value to JSON.
///
/// # Errors
///
/// When the value holds a function, a cycle, a non-finite number, or a key
/// that is not a string or number.
pub fn to_json(value: &LuaValue) -> Result<Value, JsonError> {
    let mut stack = Vec::new();
    encode(value, &mut stack)
}

fn encode(value: &LuaValue, stack: &mut Vec<*const std::ffi::c_void>) -> Result<Value, JsonError> {
    Ok(match value {
        LuaValue::Nil => Value::Null,
        LuaValue::Boolean(b) => Value::Bool(*b),
        LuaValue::Integer(i) => Value::Number((*i).into()),
        LuaValue::Number(n) => number(*n)?,
        LuaValue::String(s) => Value::String(s.to_string_lossy()),
        LuaValue::Table(t) => table(t, stack)?,
        other => return Err(JsonError::Unsupported(other.type_name())),
    })
}

/// A Lua number as JSON: whole numbers in `i64` range become integers.
fn number(n: f64) -> Result<Value, JsonError> {
    if !n.is_finite() {
        return Err(JsonError::NotFinite(n.to_string()));
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    let whole = n.fract() == 0.0 && n.abs() < 9.007_199_254_740_992e15;
    if whole {
        #[allow(clippy::cast_possible_truncation)]
        return Ok(Value::Number((n as i64).into()));
    }
    Number::from_f64(n)
        .map(Value::Number)
        .ok_or_else(|| JsonError::NotFinite(n.to_string()))
}

fn table(t: &Table, stack: &mut Vec<*const std::ffi::c_void>) -> Result<Value, JsonError> {
    let ptr = t.to_pointer();
    if stack.contains(&ptr) {
        return Err(JsonError::Cycle);
    }
    stack.push(ptr);
    let out = if is_sequence(t) {
        let mut items = Vec::new();
        for item in t.clone().sequence_values::<LuaValue>() {
            items.push(encode(&item.unwrap_or(LuaValue::Nil), stack)?);
        }
        Value::Array(items)
    } else {
        let mut map = Map::new();
        for pair in t.clone().pairs::<LuaValue, LuaValue>() {
            let Ok((k, v)) = pair else { continue };
            map.insert(key(&k)?, encode(&v, stack)?);
        }
        Value::Object(map)
    };
    stack.pop();
    Ok(out)
}

fn key(k: &LuaValue) -> Result<String, JsonError> {
    match k {
        LuaValue::String(s) => Ok(s.to_string_lossy()),
        LuaValue::Integer(i) => Ok(i.to_string()),
        LuaValue::Number(n) => Ok(match number(*n)? {
            Value::Number(num) => num.to_string(),
            _ => n.to_string(),
        }),
        other => Err(JsonError::Key(other.type_name())),
    }
}

/// Whether the table's keys are exactly `1..=n` for some `n >= 1`.
fn is_sequence(t: &Table) -> bool {
    let mut count = 0_usize;
    for pair in t.clone().pairs::<LuaValue, LuaValue>() {
        let Ok((k, _)) = pair else { return false };
        let index = match k {
            LuaValue::Integer(i) => i,
            #[allow(clippy::cast_possible_truncation)]
            LuaValue::Number(n) if n.fract() == 0.0 && n >= 1.0 => n as i64,
            _ => return false,
        };
        if index < 1 {
            return false;
        }
        count += 1;
    }
    count > 0 && t.raw_len() == count
}

/// Converts JSON to a Lua value.
///
/// # Errors
///
/// When Lua cannot allocate a table or string.
pub fn to_lua(lua: &Lua, value: &Value) -> mlua::Result<LuaValue> {
    Ok(match value {
        Value::Null => LuaValue::Nil,
        Value::Bool(b) => LuaValue::Boolean(*b),
        Value::Number(n) => n.as_i64().map_or_else(
            || LuaValue::Number(n.as_f64().unwrap_or(0.0)),
            |i| {
                #[allow(clippy::cast_precision_loss)]
                LuaValue::Number(i as f64)
            },
        ),
        Value::String(s) => LuaValue::String(lua.create_string(s)?),
        Value::Array(items) => {
            let t = lua.create_table()?;
            let mut index = 1_i64;
            for item in items {
                if item.is_null() {
                    continue;
                }
                t.raw_set(index, to_lua(lua, item)?)?;
                index += 1;
            }
            LuaValue::Table(t)
        }
        Value::Object(map) => {
            let t = lua.create_table()?;
            for (k, v) in map {
                if !v.is_null() {
                    t.raw_set(k.as_str(), to_lua(lua, v)?)?;
                }
            }
            LuaValue::Table(t)
        }
    })
}

/// Encodes JSON text the way `rex.json.encode` does.
#[must_use]
pub fn text(value: &Value, indent: bool) -> String {
    let encoded = if indent {
        serde_json::to_string_pretty(value)
    } else {
        serde_json::to_string(value)
    };
    encoded.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(code: &str) -> Value {
        let lua = Lua::new();
        let v: LuaValue = lua.load(code).eval().unwrap_or(LuaValue::Nil);
        to_json(&v).unwrap_or(Value::Null)
    }

    #[test]
    fn sequences_become_arrays_and_other_tables_objects() {
        assert_eq!(eval("return {1, 2, 3}"), serde_json::json!([1, 2, 3]));
        assert_eq!(eval("return {}"), serde_json::json!({}));
        assert_eq!(
            eval("return {[1]=1, [3]=3}"),
            serde_json::json!({"1": 1, "3": 3})
        );
        assert_eq!(eval("return {a = 1.5}"), serde_json::json!({"a": 1.5}));
    }

    #[test]
    fn cycles_and_functions_are_errors() {
        let lua = Lua::new();
        let v: LuaValue = lua
            .load("local t = {} t.t = t return t")
            .eval()
            .unwrap_or(LuaValue::Nil);
        assert_eq!(to_json(&v), Err(JsonError::Cycle));
        let f: LuaValue = lua
            .load("return {f = print}")
            .eval()
            .unwrap_or(LuaValue::Nil);
        assert!(matches!(
            to_json(&f),
            Err(JsonError::Unsupported("function"))
        ));
    }

    #[test]
    fn nulls_in_arrays_are_dropped() {
        let lua = Lua::new();
        let v = to_lua(&lua, &serde_json::json!([1, null, 2])).unwrap_or(LuaValue::Nil);
        assert_eq!(to_json(&v), Ok(serde_json::json!([1, 2])));
    }
}
